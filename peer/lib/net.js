const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const Hyperswarm = require('hyperswarm')
const Protomux = require('protomux')
const Links = require('./links')
const { Lan } = require('./lan')

const rank = { relay: 0, direct: 1, lan: 2 }
const hex = buf => b4a.toString(buf, 'hex')

function key(value) {
  if (typeof value === 'string' && /^[0-9a-f]{64}$/i.test(value)) return b4a.from(value, 'hex')
  if (value instanceof Uint8Array && value.length === 32) return b4a.from(value)
  if (Array.isArray(value) && value.length === 32 &&
      value.every(n => Number.isInteger(n) && n >= 0 && n <= 255)) return b4a.from(value)
  throw new Error('Expected a 32-byte key')
}

function relays(values) {
  if (!Array.isArray(values) || values.length > 256) throw new Error('Invalid relays')
  return values.map(key)
}

function bootstrapNodes(values) {
  if (values === undefined) return
  if (!Array.isArray(values) || values.length > 256) throw new Error('Invalid bootstrap list')
  return values.map(value => {
    let host = value?.host
    let port = value?.port
    if (typeof value === 'string') {
      const parts = value.split(':')
      host = parts[0]
      port = parts.length === 2 ? Number(parts[1]) : 0
    }
    if (typeof host !== 'string' || !/^[a-z0-9.-]{1,253}$/i.test(host) ||
        !Number.isInteger(port) || port < 1 || port > 65535) throw new Error('Invalid bootstrap node')
    return { host, port }
  })
}

function route(conn) {
  if (conn.relay) return 'relay'
  // HyperDHT pairs a blind relay with a control stream on the same UDX endpoint.
  const raw = conn.rawStream
  for (const s of raw?.socket?.streams || []) {
    if (s !== raw && s.remoteHost === raw.remoteHost && s.remotePort === raw.remotePort) return 'relay'
  }
  return 'direct'
}

const gone = 'sandio/removed/1'

class Net {
  constructor(opts, io, bind) {
    const bootstrap = bootstrapNodes(opts.bootstrap)
    this.port = opts.port ?? 42638
    if (!Number.isInteger(this.port) || this.port < 0 || this.port > 65535) throw new Error('Invalid port')
    if (opts.lan !== undefined && typeof opts.lan !== 'boolean') throw new Error('Invalid LAN setting')
    this.relays = relays(opts.relays ?? [])
    const seed = key(opts.seed)
    this.keyPair = crypto.keyPair(seed)
    seed.fill(0)
    this.key = hex(this.keyPair.publicKey)
    // Which log this person writes in, for each room that came from a backup.
    this.logs = opts.logs ?? {}
    this.io = io
    this.links = new Links(io)
    this.rooms = new Map()
    this.sessions = new Map()
    this.active = opts.active ?? null
    this.viewed = null
    this.bind = bind
    this.lan = null
    this.swarm = null
    this.closed = false
    this.addresses = []
    this.busy = false
    this.timers = new Set()

    if (bootstrap?.length !== 0) {
      this.swarm = new Hyperswarm({
        keyPair: this.keyPair, bootstrap,
        relayThrough: force => force && this.relays.length ? this.relays : null
      })
      this.swarm.on('connection', (conn, info) => this.accept(conn, route(conn), info))
      const dht = this.swarm.dht
      dht.on('network-update', () => this.status())
      dht.fullyBootstrapped().then(() => this.status(), () => this.status())
    }
    this.network({ lan: opts.lan ?? true })
  }

  network({ lan, relays: list }) {
    if (lan !== undefined && typeof lan !== 'boolean') throw new Error('Invalid LAN setting')
    if (list !== undefined) this.relays = relays(list)
    if (lan && !this.lan) {
      this.lan = new Lan(this, this.port, this.bind)
      this.beacons()
    } else if (lan === false && this.lan) {
      this.lan.close()
      this.lan = null
      this.lanStatus([], false)
    }
    this.status()
  }

  lanStatus(addresses, busy) {
    this.addresses = addresses
    this.busy = busy
    this.status()
  }

  status() {
    if (this.closed) return
    const dht = this.swarm?.dht
    const event = {
      e: 'net', dht: !!(dht?.bootstrapped && dht.online), lan: this.addresses,
      firewalled: dht?.firewalled ?? true, port_busy: this.busy
    }
    const str = JSON.stringify(event)
    if (this.lastStatus !== str) this.io.event(event)
    this.lastStatus = str
  }

  beacons() {
    this.lan?.topics(Array.from(this.rooms.values()).flatMap(room => room.topics))
  }

  // members() and optional admit(peerHex) read the current validated view synchronously.
  // replicate(conn, mux, peerHex) may only attach cores belonging to this room.
  join(id, hooks) {
    const member = hooks.memberTopic ? key(hooks.memberTopic) : null
    const invite = hooks.inviteTopic ? key(hooks.inviteTopic) : null
    const topics = [member, invite].filter(Boolean)
    if (!topics.length || this.closed) throw new Error('Cannot join room')
    const previous = this.rooms.get(id)
    if (previous) {
      // Promotion must keep the approved Noise session alive for the first
      // replication. Rotating an invite must preserve existing member streams.
      const same = member && previous.member && b4a.equals(member, previous.member)
      for (const d of previous.discoveries) d.destroy().catch(() => {})
      if (same) {
        previous.invite = invite
        previous.topics = topics
        previous.hooks = hooks
        for (const s of this.sessions.values()) {
          if (s.joining.delete(previous) && !s.authorized.has(previous)) this.drop(s)
        }
        this.refresh(id)
        if (this.swarm) previous.discoveries = topics.map(topic => this.swarm.join(topic))
        this.beacons()
        return
      }
      for (const s of this.sessions.values()) {
        if (s.authorized.has(previous)) this.drop(s)
        if (s.joining.delete(previous) && s.link?.room.id === id) s.link.close()
      }
    }
    const room = { id, hooks, member, invite, topics, members: new Set(), discoveries: [] }
    this.rooms.set(id, room)
    this.refresh(id)
    if (!this.rooms.has(id)) throw new Error('Not a current member')
    if (this.swarm) room.discoveries = topics.map(topic => this.swarm.join(topic))
    this.beacons()
  }

  // Goes straight to a device whose key is known, instead of only looking for its topic.
  seek(peer, on) {
    if (this.closed || !this.swarm) return
    if (on) this.swarm.joinPeer(key(peer))
    else this.swarm.leavePeer(key(peer))
  }

  // After sleep, retries may have run out and connections may be dead without notice.
  search() {
    for (const s of this.sessions.values()) s.conn.sendKeepAlive()
    for (const room of this.rooms.values()) {
      for (const d of room.discoveries) d.refresh().catch(() => {})
    }
  }

  // Soon after someone is gone, looks for them and says where to find this device. The network
  // does so by itself only every ten minutes, and an old copy of a restored account takes
  // the address that both share with it when it stops.
  again() {
    if (this.closed || !this.swarm || this.timers.size) return
    for (const ms of [15000, 75000]) {
      const timer = setTimeout(() => {
        this.timers.delete(timer)
        this.swarm.server.refresh()
        for (const room of this.rooms.values()) {
          for (const d of room.discoveries) d.refresh().catch(() => {})
        }
      }, ms)
      this.timers.add(timer)
    }
  }

  // The account was restored on another device. Friends who dial it must not end up here.
  hide() {
    this.swarm?.server.close().catch(() => {})
  }

  // Call synchronously on every membership change, including local removal.
  refresh(id) {
    const room = this.rooms.get(id)
    if (!room) return
    const members = new Set()
    try {
      for (const m of room.hooks.members?.() || []) {
        members.add(hex(key(m.key ?? m)))
        if (members.size > 256 * 5) throw new Error('Too many members')
      }
    } catch {
      members.clear()
    }
    room.members = members
    if (room.member && !members.has(this.key)) return this.leave(id)
    for (const session of this.sessions.values()) this.sync(session)
  }

  // keep: sessions that other rooms may still use outlive this one.
  leave(id, keep = false) {
    const room = this.rooms.get(id)
    if (!room) return
    this.rooms.delete(id)
    for (const d of room.discoveries) d.destroy().catch(() => {})
    for (const s of this.sessions.values()) {
      const joining = s.joining.delete(room)
      if (s.authorized.has(room) || (joining && !(keep && s.authorized.size))) this.drop(s)
    }
    this.beacons()
  }

  activate(id) {
    if (this.active === id) return
    this.active = id
    for (const s of this.sessions.values()) {
      s.link?.close()
      this.live(s)
    }
  }

  // Says who has Sandio open in a room that has no live links here.
  watch(id) {
    this.viewed = id
    this.online = null
    this.presence()
  }

  presence() {
    if (this.viewed === null || this.closed) return
    const room = this.rooms.get(this.viewed)
    const peers = room ? [...this.sessions.values()].filter(s => s.authorized.has(room)).map(s => s.peer).sort() : []
    const now = peers.join()
    if (this.online === now) return
    this.online = now
    this.io.event({ e: 'online', room: this.viewed, peers })
  }

  accept(conn, path, info) {
    conn.on('error', () => {})
    const peer = hex(conn.remotePublicKey)
    if (this.closed || peer === this.key || conn.destroying) return conn.destroy()
    const prev = this.sessions.get(peer)
    if (prev) {
      // Two people compare numbers that belong to this connection.
      if (prev.pinned && !prev.conn.destroying) return conn.destroy()
      const better = rank[path] - rank[prev.route] ||
        b4a.compare(prev.conn.handshakeHash, conn.handshakeHash)
      if (better <= 0 && !prev.conn.destroying) {
        info?.reconnect(false)
        return conn.destroy()
      }
      prev.info?.reconnect(false)
      this.drop(prev)
    }
    const mux = Protomux.from(conn)
    const s = { peer, conn, mux, route: path, info, authorized: new Set(), joining: new Set(), link: null }
    this.sessions.set(peer, s)
    s.timeout = setTimeout(() => this.drop(s), 15000)
    conn.once('close', () => this.disconnected(s))
    if (path === 'relay') conn.rawStream.once('remote-changed', () => { s.route = 'direct' })
    this.links.attach(s, () => this.current(s), topic => this.refuse(s, topic))
    mux.pair({ protocol: 'sandio/devices/1' }, topic => topic && this.refuse(s, topic))
    mux.pair({ protocol: gone }, topic => {
      for (const room of s.authorized) {
        if (topic && b4a.equals(room.member, topic)) room.hooks.dismissed?.()
      }
    })
    this.sync(s)
  }

  // Someone who was removed still dials in until they hear about it. The topic
  // shows they once held the community key. They treat this only as a hint.
  refuse(s, topic) {
    for (const room of this.rooms.values()) {
      if (!room.member || !b4a.equals(room.member, topic) || room.members.has(s.peer)) continue
      if (!room.hooks.removed?.(s.peer)) continue
      s.mux.createChannel({ protocol: gone, id: topic })?.open()
    }
  }

  allowed(s, room) {
    if (!room?.member || !room.members.has(this.key) || !room.members.has(s.peer)) return false
    return !room.hooks.admit || room.hooks.admit(s.peer) === true
  }

  sync(s) {
    if (s.conn.destroying || s.conn.destroyed) return
    try {
      for (const room of s.authorized) {
        if (!this.allowed(s, room)) return this.drop(s)
      }
      for (const room of this.rooms.values()) {
        if (s.authorized.has(room)) continue
        const { hooks, invite } = room
        if (this.allowed(s, room)) {
          s.authorized.add(room)
          clearTimeout(s.timeout)
          if (s.link?.room.id === room.id && !s.link.room.member) s.link.close()
          const task = hooks.replicate?.(s.conn, s.mux, s.peer)
          if (task?.then) task.catch(() => this.drop(s))
        } else if (invite && hooks.join && !s.joining.has(room)) {
          s.joining.add(room)
          // Only the join protocol can call open after verifying the role-bound proof.
          const open = check => this.candidate(s, room, check)
          const hold = ms => {
            clearTimeout(s.timeout)
            if (!s.authorized.size) s.timeout = setTimeout(() => this.drop(s), ms)
          }
          const pin = on => { s.pinned = on }
          const task = hooks.join({ conn: s.conn, mux: s.mux, peer: s.peer, open, hold, pin })
          if (task?.then) task.catch(() => this.drop(s))
        }
      }
      if (!s.authorized.size && !s.joining.size) return this.drop(s)
      this.live(s)
      this.presence()
    } catch {
      this.drop(s)
    }
  }

  candidate(s, room, check) {
    const allowed = () => this.active === room.id && this.rooms.get(room.id) === room &&
      this.sessions.get(s.peer) === s && !s.authorized.has(room)
    if (!allowed() || s.link || s.conn.destroying) return false
    clearTimeout(s.timeout)
    if (!s.authorized.size) s.timeout = setTimeout(() => this.drop(s), 120000)
    const candidate = { id: room.id, topic: room.invite, member: false, allowed, check }
    s.mux.pair({ protocol: 'sandio/approval/1', id: room.invite }, () => {
      if (allowed()) this.links.start(s, candidate)
    })
    this.links.start(s, candidate)
    return !!s.link
  }

  current(s) {
    const room = this.rooms.get(this.active)
    if (!s.authorized.has(room) || s.conn.destroying) return null
    const allowed = () => this.active === room.id && this.sessions.get(s.peer) === s &&
      this.rooms.get(room.id) === room && s.authorized.has(room)
    return { id: room.id, topic: room.member, member: true, allowed,
      welcome: () => room.hooks.welcomed?.() }
  }

  live(s) {
    const room = this.current(s)
    if (room) this.links.start(s, room)
  }

  drop(s) {
    clearTimeout(s.timeout)
    s.link?.close()
    s.conn.destroy()
  }

  disconnected(s) {
    clearTimeout(s.timeout)
    if (this.sessions.get(s.peer) !== s) return
    this.sessions.delete(s.peer)
    this.presence()
    if (this.closed || !this.swarm) return
    if (s.authorized.size) this.again()
    if (s.route !== 'lan') return
    // A LAN upgrade may have cancelled the swarm's normal retry.
    for (const room of s.authorized) {
      if (this.rooms.get(room.id) !== room || !room.members.has(s.peer)) continue
      this.swarm.status(room.member)?.refresh().catch(() => {})
    }
  }

  async close() {
    if (this.closed) return
    this.closed = true
    for (const timer of this.timers) clearTimeout(timer)
    this.lan?.close()
    for (const s of this.sessions.values()) this.drop(s)
    this.rooms.clear()
    try {
      // Cancel the announcer before discovery waits for an offline bootstrap.
      if (this.swarm) await Promise.all([this.swarm.server.close(), this.swarm.destroy()])
    } finally {
      this.keyPair.secretKey.fill(0)
    }
  }
}

module.exports = Net
