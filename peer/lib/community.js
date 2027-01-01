const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, key, name, secret, rank, devices, person, writerOf } = require('./rules')
const { read, open, append, page, bans, tails, renew } = require('./rooms')
const { listen, topics, replicate } = require('./join')
const Devices = require('./devices')
const Looks = require('./looks')
const Emojis = require('./emojis')
const Extras = require('./extras')
const { Renew, writes } = require('./renew')
const backup = require('./backup')
const { Vault, Cache, Turns } = require('./vault')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

function code(value) {
  if (secret(value)) return value
  if (value?.length === 10 && (value instanceof Uint8Array || Array.isArray(value)) &&
      value.every(n => Number.isInteger(n) && n >= 0 && n <= 255)) return hex(Uint8Array.from(value))
  throw new Error('Invalid invite')
}

function idOf(room) {
  return typeof room === 'string' ? room : room?.id ?? room?.room ?? room?.tag
}

function operation(cmd) {
  const { c, name, id, channel, body, media, reply, locked, kind, key, role, ban } = cmd
  switch (c) {
    case 'post': return { t: 'msg', id, channel, body, media, reply, ts: Date.now() }
    case 'edit': return { t: 'msg.edit', id, body, ts: Date.now() }
    case 'delete': return { t: 'msg.delete', id }
    case 'role': return { t: 'member.role', key, role }
    case 'remove': return { t: 'member.remove', key, ban }
    case 'unban': return { t: 'member.unban', key }
    case 'room.name': return { t: c, name }
    case 'invite.reset': return { t: 'room.invite', invite: hex(crypto.randomBytes(10)) }
    case 'channel.add':
    case 'channel.edit':
    case 'channel.remove': return { t: c, id, name, locked, kind }
    default: throw new Error('Unknown command')
  }
}

// The next owner. Of two with the same role, the one who has been here longer.
function heir(meta, me) {
  return meta.members.filter(m => m.key !== me.key).sort((a, b) => rank(b.role) - rank(a.role))[0]
}

class Room {
  constructor(app, saved, legacy) {
    this.app = app
    this.id = idOf(saved)
    if (typeof this.id !== 'string' || !/^[a-f0-9]{16}$/.test(this.id)) throw new Error('Invalid room id')
    this.secret = code(saved.secret)
    this.invite = saved.invite == null ? null : code(saved.invite)
    this.name = saved.name || ''
    this.legacy = legacy
    this.key = this.enc = this.base = this.meta = this.me = null
    this.joins = new Map()
    this.banned = new Set()
    this.gone = new Set()
    this.tails = new Map()
    this.output = Promise.resolve()
  }

  emit(event) {
    if (!this.closed) this.app.net.io.event({ room: this.id, ...event })
  }

  status(state) {
    const { key, enc, invite, meta, me } = this
    state ||= key ? (me ? 'open' : meta ? 'removed' : 'failed') : (this.legacy ? 'legacy' : 'joining')
    const event = { e: 'room', state, key, enc, name: meta?.name ?? this.name, invite,
      role: me?.role ?? null, me: me?.key ?? null,
      members: meta?.members.map(({ key, name, role, devices = [] }) =>
        ({ key, name, role, devices: devices.map(({ key, name }) => ({ key, name })) })) || [],
      bans: [...this.banned], channels: meta?.channels || [], conflict: !!this.conflict, dropped: !!this.dropped,
      writes: this.writes ?? null }
    const json = JSON.stringify(event)
    if (this.last !== json) this.emit(event)
    this.last = json
    this.app.devices?.changed()
  }

  failure(base) {
    if (this.closed) return
    if (base === this.base) {
      this.app.net.leave(this.id)
      this.status('failed')
    }
    this.emit({ e: 'note', text: 'Community sync failed' })
  }

  discover() {
    const topic = this.topic = topics(this.invite || this.secret, this.enc)
    // Friends should only find the copy that can write.
    if (this.writes === 'replaced') return
    for (const join of this.joins.values()) join.close()
    this.app.net.join(this.id, {
      memberTopic: topic.memberTopic, inviteTopic: topic.inviteTopic,
      members: () => this.meta?.members.flatMap(devices) || [],
      replicate: (conn, mux, peer) => {
        this.looks.attach(conn, mux)
        this.emojis.attach(conn, mux)
        this.extras.attach(conn, mux)
        this.vault.attach(conn, mux)
        this.renew.attach(conn, mux, peer)
        return replicate(this.base, conn, mux, writerOf(this.meta, peer))
      },
      join: session => listen(this, session),
      removed: peer => this.banned.has(peer) || this.gone.has(peer),
      dismissed: () => this.drop(true),
      welcomed: () => this.drop(false)
    })
  }

  // A member's claim, so it changes nothing but a warning. See Net.refuse.
  drop(dropped) {
    if (this.closed || !!this.dropped === dropped) return
    this.dropped = dropped
    this.status()
  }

  refresh(meta) {
    if (this.closed) return
    const prev = this.me
    // The log keeps bans. Remember plain removals for as long as the app runs.
    for (const d of this.meta?.members.flatMap(devices) || []) this.gone.add(d.key)
    for (const d of meta?.members.flatMap(devices) || []) this.gone.delete(d.key)
    this.meta = meta
    this.me = person(meta, this.app.net.key)
    const invite = meta?.invite ?? null
    if (this.me && (!prev || this.invite !== invite)) {
      this.invite = invite
      this.discover()
    } else {
      this.app.net.refresh(this.id)
    }
    this.looks?.refresh()
    this.emojis?.refresh()
    this.extras?.refresh()
    if (rank(this.me?.role) < 1) {
      for (const join of this.joins.values()) if (join.host) join.close()
    }
  }

  publish() {
    const base = this.base
    if (this.dirty) return this.output
    this.dirty = true
    this.output = this.output.then(async () => {
      this.dirty = false
      if (this.closed || base !== this.base) return
      const view = base.view.snapshot()
      try {
        const list = await bans(view)
        if (this.closed || base !== this.base) return
        this.banned = new Set(list)
        const before = this.writes
        this.writes = await writes(this, view)
        this.renew.refresh()
        if (this.writes === 'replaced') {
          this.app.net.leave(this.id)
          this.app.net.hide()
        } else if (before === 'waiting' && !this.writes) this.app.net.again()
        this.status(this.pending ? 'pending' : undefined)
        if (this.me) await tails(this, view, this.meta.channels)
        if (this.me) await this.vault.update(view)
      } finally {
        await view.close()
      }
    }).catch(() => this.failure(base))
    return this.output
  }

  async install(base, meta) {
    const old = this.base
    this.base = base
    this.key = hex(base.key)
    this.enc = hex(base.encryptionKey)
    this.pending = null
    this.tails.clear()
    this.me = null
    this.looks?.close()
    this.looks = new Looks(this)
    this.emojis?.close()
    this.emojis = new Emojis(this)
    this.extras?.close()
    this.extras = new Extras(this)
    this.vault?.close()
    this.vault = new Vault(this)
    this.renew?.close()
    this.renew = new Renew(this)
    this.writes = await writes({ me: person(meta, this.app.net.key), base, app: this.app }, base.view)
    this.refresh(meta)
    base.on('update', () => {
      if (!this.closed && this.base === base) this.publish()
    })
    if (old) await old.close()
    await this.publish()
  }

  async load(saved, createName) {
    if (this.loading || this.base || this.pending) throw new Error('Room already open')
    if (!createName && !saved.key && !saved.enc) {
      this.discover()
      return this.status()
    }
    if (!this.app.home || (!createName && (!key(saved.key) || !key(saved.enc)))) {
      throw new Error('Invalid saved community')
    }
    const enc = createName ? hex(crypto.randomBytes(32)) : saved.enc
    const base = await open(this, createName ? null : saved.key, enc, createName)
    try {
      const meta = await read(base.view, 'meta')
      if (!meta && createName) throw new Error('Missing community log')
      await this.install(base, meta)
      if (!meta) this.emit({ e: 'note', text: 'No local membership log for this community' })
    } catch (err) {
      await base.close()
      throw err
    }
  }

  async accept(join, welcome) {
    if (this.loading || (this.meta && this.meta.members.length !== 1) ||
        [...this.app.rooms.values()].some(r => r.key === welcome.key)) return join.close()
    this.loading = this.bootstrap(join, welcome)
    try {
      await this.loading
    } finally {
      this.loading = null
    }
  }

  async bootstrap(join, { key, enc }) {
    const base = await open(this, key, enc)
    try {
      if (!join.current()) return
      const { conn, peer } = join
      const thisKey = this.app.net.key
      const vouched = meta => {
        const host = person(meta, peer)
        return !!host && (rank(host.role) >= 1 || host === person(meta, thisKey))
      }
      // Only the approved Noise peer may seed a new store. Do not replace an
      // upgraded room or expose live links until the log validates both ends.
      const previous = await read(base.view, 'meta')
      if (!join.current() || (previous && !vouched(previous))) {
        return join.close()
      }
      const meta = await new Promise((resolve, reject) => {
        const timer = setTimeout(cancel, 30000)
        function cancel() { done(null) }
        function done(value) {
          clearTimeout(timer)
          conn.removeListener('close', cancel)
          base.removeListener('update', check)
          resolve(value)
        }
        async function check() {
          try {
            const meta = await read(base.view, 'meta')
            if (vouched(meta) && person(meta, thisKey) &&
                writerOf(meta, thisKey) === hex(base.local.key)) done(meta)
          } catch (err) {
            reject(err)
            cancel()
          }
        }
        this.cancel = cancel
        conn.once('close', cancel)
        base.on('update', check)
        replicate(base, conn, conn.userData)
        check()
      })
      if (!meta || !join.current() || (this.meta && this.meta.members.length !== 1)) return join.close()
      // The remote count was only a hint. A larger key must have had more
      // than one member before it admitted this singleton.
      if (this.key && this.key < key && meta.members.length <= 2) return join.close()
      await this.install(base, meta)
    } finally {
      this.cancel = null
      if (this.base !== base) await base.close()
    }
  }

  async write(op) {
    if (!this.me || this.closed) throw new Error('Not a member')
    if (this.writes) {
      throw new Error(this.writes === 'waiting' ? 'Wait until a friend from this room is online'
        : 'Your account was restored on another device')
    }
    await append(this.base, op)
    await this.publish()
  }

  renewal() {
    return renew(this.app.net, this.key)
  }

  // For a room with nobody else in it. Only the person knows that nobody joined after the backup.
  async resume() {
    if (this.writes !== 'waiting' || this.loading) return
    // Two different versions of one log would end this person's membership for everyone.
    if (this.meta.members.length > 1) throw new Error('Wait until a friend from this room is online')
    const { net } = this.app
    const op = { t: 'member.writer', key: net.key, ...this.renewal() }
    const { key, enc } = this
    this.loading = (async () => {
      await this.base.close()
      const old = await open(this, key, enc, null, net.logs[key].slice(0, -1))
      try {
        await append(old, op)
        await old.update()
      } finally {
        await old.close()
      }
      const base = await open(this, key, enc)
      this.base = null
      await this.install(base, await read(base.view, 'meta'))
    })()
    try {
      await this.loading
    } finally {
      this.loading = null
    }
  }

  // The log needs someone else who keeps it in order. Right after a new owner was chosen
  // nobody does yet, and leaving then would break this room.
  async replaced() {
    const own = this.base.local.key
    const ready = () => !this.base.system.indexers.some(i => b4a.equals(i.key, own)) || this.base.system.indexers.length > 1
    for (let i = 0; i < 100 && !this.closed && !ready(); i++) await new Promise(resolve => setTimeout(resolve, 100))
    if (this.closed || !ready()) throw new Error('Wait until the new owner is online')
  }

  async leave() {
    await this.replaced()
    this.leaving = true
    try {
      const own = this.app.net.key
      await append(this.base, this.me?.key === own ? { t: 'member.leave' } : { t: 'device.remove', key: own })
      const local = this.base.local
      await local.core.replicator.push(local.length - 1)
      await this.heard(local.core, local.length - 1)
    } finally {
      this.leaving = false
      if (this.departure) {
        this.refresh(this.departure)
        this.status()
      }
    }
  }

  // This device may be gone the next moment, so everyone who is connected gets the goodbye first.
  async heard(core, last) {
    for (let i = 0; i < 50 && !this.closed; i++) {
      const peers = core.replicator.peers
      if (peers.length ? peers.every(p => p.remoteBitfield.get(last)) : i >= 5) return
      await new Promise(resolve => setTimeout(resolve, 100))
    }
  }

  async close(forget) {
    this.closed = true
    this.cancel?.()
    this.looks?.close(forget)
    this.emojis?.close(forget)
    this.extras?.close(forget)
    this.vault?.close(forget)
    this.renew?.close()
    this.app.net.leave(this.id)
    for (const join of this.joins.values()) join.close()
    await this.loading?.catch(() => {})
    await this.output
    await this.base?.close()
  }
}

class Community {
  constructor(net, opts) {
    this.net = net
    this.home = opts.home
    this.name = opts.name ?? 'Member'
    if (!name(this.name)) throw new Error('Invalid name')
    this.rooms = new Map()
    if (this.home) this.cache = new Cache(path.join(this.home, 'vaults', 'cache'), opts.cache)
    this.turns = new Turns(6)
    // Every saved room, also one that could not be opened.
    this.known = new Set(opts.rooms.map(idOf))
  }

  async add(saved, legacy, createName) {
    const r = new Room(this, saved, legacy)
    if (this.rooms.has(r.id)) throw new Error('Room already exists')
    this.rooms.set(r.id, r)
    this.known.add(r.id)
    try {
      await r.load(saved, createName)
    } catch (err) {
      this.rooms.delete(r.id)
      await r.close()
      throw err
    }
  }

  // A room on a linked device, seeded by its owner's PC.
  async attach(saved, source) {
    await this.forget(saved.id)
    const r = new Room(this, saved, false)
    this.rooms.set(r.id, r)
    try {
      r.loading = r.bootstrap(source, saved)
      await r.loading
    } catch {
      // Reported by the missing membership below.
    } finally {
      r.loading = null
      if (!r.me) await this.forget(r.id)
    }
    this.share()
  }

  async forget(id) {
    const r = this.rooms.get(id)
    if (!r) return
    this.rooms.delete(id)
    await r.close(true)
    this.share()
  }

  // The app of a linked device saves this list.
  share() {
    if (!this.devices.owner || this.devices.erased) return
    this.net.io.event({ e: 'rooms', rooms: [...this.rooms.values()].filter(r => r.me)
      .map(({ id, secret, key, enc, invite, meta }) => ({ id, name: meta.name, secret, key, enc, invite })) })
  }

  async command(cmd) {
    const { c, room } = cmd
    if (c.startsWith('device.')) return this.devices.command(cmd)
    if (c === 'profile.set') return this.devices.face.set(cmd)
    if (c === 'backup.create') {
      if (this.devices.owner) throw new Error('Make the backup on your main device')
      if (this.saving) throw new Error('A backup is already being made')
      this.saving = true
      try {
        return await backup.create({ ...cmd, state: { ...cmd.state, logs: this.net.logs } }, this)
      } finally {
        this.saving = false
      }
    }
    const id = idOf(room)
    const r = this.rooms.get(id)
    if (c === 'admit' || c === 'link.close') {
      const link = this.net.links.open.get(cmd.link)
      const join = link && !link.room.member && this.rooms.get(link.room.id)?.joins.get(link.session.peer)
      if (c === 'link.close') {
        if (join) join.close()
        return this.net.links.close(cmd.link)
      }
      if (!join) throw new Error('Unknown approval')
      return join.approve(link)
    }
    if (c === 'name') {
      if (!name(cmd.name)) throw new Error('Invalid name')
      this.name = cmd.name
      for (const room of this.rooms.values()) {
        if (room.me) await room.write({ t: 'member.name', name: this.name })
      }
      return
    }
    // What someone is up to, in all their rooms.
    if (c === 'status') {
      for (const room of this.rooms.values()) if (room.me) room.extras.set('status:' + room.me.key, cmd.text)
      return
    }
    if (c === 'account.leave') return this.quit()
    if (c === 'room.active' || c === 'room.view') {
      if (room !== null && !r) throw new Error('Unknown room')
      // A viewed room shows its messages while the active one keeps the live links.
      if (c === 'room.active') this.net.activate(id ?? null)
      else this.net.watch(id ?? null)
      if (!r) return
      if (c === 'room.active') for (const join of r.joins.values()) join.activate()
      r.tails.clear()
      if (r.me) await r.publish()
      return
    }
    if (this.devices.owner && ['room.add', 'room.create', 'room.upgrade', 'room.leave'].includes(c)) {
      throw new Error('Add and leave rooms on your main device')
    }
    const saved = typeof room === 'string' ? { ...cmd, id } : room
    if (c === 'room.add') return this.add(saved, false)
    if (c === 'room.create' || c === 'room.upgrade') {
      if (!name(cmd.name)) throw new Error('Invalid room name')
      if (r && c === 'room.upgrade') return r.load(saved, cmd.name)
      return this.add(saved, c === 'room.upgrade', cmd.name)
    }
    if (!r) throw new Error('Unknown room')
    if (c === 'room.resume') return r.resume()
    if (c === 'look') {
      if (!r.looks) throw new Error('Not a member')
      return r.looks.set(cmd.kind, cmd.data, cmd.file)
    }
    if (c === 'emoji.add' || c === 'emoji.remove') {
      if (!r.emojis) throw new Error('Not a member')
      return c === 'emoji.add' ? r.emojis.add(cmd.name, cmd.data ?? null, cmd.file) : r.emojis.remove(cmd.name)
    }
    if (c === 'extra') {
      if (!r.extras) throw new Error('Not a member')
      return r.extras.set(cmd.k, cmd.v)
    }
    if (c.startsWith('vault.')) {
      if (!r.vault) throw new Error('Not a member')
      return r.vault.command(cmd)
    }
    if (c === 'room.leave') {
      const alone = r.meta?.members.length === 1
      if (r.me?.role === 'owner' && !alone) throw new Error('Make someone else the owner first')
      if (r.me && !alone && !r.writes) await r.leave()
      this.rooms.delete(id)
      this.known.delete(id)
      // Closing the room also closes connections, so tell linked devices first.
      await this.devices.changed()
      await r.close(true)
      return
    }
    if (c === 'history') {
      if (!r.me || !r.meta.channels.some(ch => ch.id === cmd.channel && ch.kind === 'text')) {
        throw new Error('Unknown channel')
      }
      return page(r.base.view, cmd.channel, cmd.before, cmd.limit)
    }
    return r.write(operation(cmd))
  }

  // Before this account is deleted: says goodbye everywhere, as far as the others are online.
  // A room that this person owns goes to whoever has the highest role in it.
  async quit() {
    if (this.devices.owner) throw new Error('Delete the account on your main device')
    for (const { key } of [...this.devices.list]) await this.devices.unlink(key).catch(() => {})
    await Promise.all([...this.rooms.values()].map(async r => {
      if (!r.me || r.writes || r.meta.members.length === 1) return
      if (r.me.role === 'owner') await r.write({ t: 'member.role', key: heir(r.meta, r.me).key, role: 'owner' })
      await r.leave()
    }).map(p => p.catch(() => {})))
  }

  async close() {
    this.devices?.close()
    await Promise.all([...this.rooms.values()].map(r => r.close()))
    this.rooms.clear()
    this.cache?.close()
  }
}

module.exports = async function createCommunity(net, opts) {
  const app = new Community(net, opts)
  for (const saved of opts.rooms) {
    // One damaged room must not keep the others from opening.
    try {
      await app.add(saved, !saved.key && !saved.joining)
    } catch (err) {
      net.io.event({ e: 'room', room: idOf(saved) ?? null, state: 'failed', key: saved?.key ?? null,
        enc: saved?.enc ?? null, name: saved?.name ?? '', invite: saved?.invite ?? null, role: null,
        members: [], bans: [], channels: [], error: err.message })
    }
  }
  app.devices = new Devices(app, opts)
  return app
}
