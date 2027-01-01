const b4a = require('b4a')
const c = require('compact-encoding')
const { hex, bytes, name, key, secret, person } = require('./rules')
const { signDevice } = require('./rooms')
const { hash, Proof } = require('./proof')
const Face = require('./face')

// Names in Net.rooms. Room ids are 16 hexadecimal characters, so these never collide.
const HOME = 'devices'
const PAIR = 'pair'
const LIMIT = 4
const protocol = 'sandio/devices/1'

const roomId = id => typeof id === 'string' && /^[0-9a-f]{16}$/.test(id)

function json(channel, value) {
  return channel.messages[0].send(b4a.from(JSON.stringify(value)))
}

// Either end may be ready first. See replicate in join.js.
function pair(mux, spec, start) {
  mux.pair(spec, start)
  start()
}

// A person's own devices. The main one, a PC or a phone, has a list. A linked device has an owner.
class Devices {
  constructor(app, { devices, owner = null }) {
    // An empty list still answers devices that were unlinked while they were offline.
    this.used = !!owner || !!devices
    devices ||= []
    this.app = app
    this.net = app.net
    if (!Array.isArray(devices) || devices.length > LIMIT ||
        devices.some(d => !key(d?.key) || !name(d.name))) throw new Error('Invalid devices')
    if (owner && (!key(owner.key) || !key(owner.topic) || devices.length)) throw new Error('Invalid owner')
    this.list = devices.map(({ key, name }) => ({ key, name }))
    this.owner = owner && { key: owner.key, topic: owner.topic }
    this.open = new Map()
    this.pairing = null
    this.face = new Face(this)
    this.update()
  }

  get topic() {
    return this.owner ? this.owner.topic : hex(hash(this.net.keyPair.secretKey, 'sandio/devices/v1'))
  }

  get peers() {
    return this.owner ? [this.owner.key] : this.list.map(d => d.key)
  }

  update() {
    if (!this.used) return
    if (this.net.rooms.has(HOME)) return this.net.refresh(HOME)
    this.net.join(HOME, {
      memberTopic: this.topic,
      members: () => [this.net.key, ...this.peers],
      // Only former devices know this topic, and only the owner can say so to a device.
      removed: () => !this.owner,
      dismissed: () => this.owner && this.erase(),
      replicate: (conn, mux, peer) => {
        const start = () => {
          if (!conn.destroying && this.peers.includes(peer)) new Session(this, conn, mux, peer)
        }
        pair(mux, { protocol, id: bytes(this.topic) }, start)
        this.face.attach(conn, mux, peer)
      }
    })
  }

  save() {
    this.net.io.event({ e: 'devices', devices: this.list })
  }

  changed() {
    return Promise.all([...this.open.values()].map(s => s.offer()))
  }

  async command({ c, code, name: display, yes, key: id, peer, auto }) {
    switch (c) {
      case 'device.invite':
        if (this.owner) throw new Error('Link other devices from your main device')
        if (this.list.length >= LIMIT) throw new Error('Unlink a device first')
        return this.start(code, this.app.name, false, peer, auto)
      case 'device.join':
        if (this.owner || this.list.length || this.app.rooms.size) throw new Error('Already in use')
        return this.start(code, display, true, peer, auto)
      case 'device.answer':
        if (!this.pairing?.peer) throw new Error('Approval expired')
        return this.pairing.answer(yes === true)
      case 'device.cancel':
        return this.pairing?.end()
      case 'device.unlink':
        return this.owner ? this.leave() : this.unlink(id)
      default:
        throw new Error('Unknown command')
    }
  }

  start(code, display, device, expected = null, auto = false) {
    if (!secret(code) || !name(display) || (expected !== null && !key(expected)) ||
        expected === this.net.key) throw new Error('Invalid code')
    this.pairing?.end()
    this.pairing = new Pairing(this, bytes(code), display, device, expected, auto === true)
  }

  // Trust ends first. Whatever happens to the rest, this device gets no new rooms.
  async unlink(id) {
    if (!this.list.some(d => d.key === id)) throw new Error('Unknown device')
    this.list = this.list.filter(d => d.key !== id)
    this.save()
    await this.open.get(id)?.dismiss()
    let failed = false
    for (const room of this.app.rooms.values()) {
      if (!room.me?.devices?.some(d => d.key === id)) continue
      await room.write({ t: 'device.remove', key: id }).catch(() => { failed = true })
    }
    this.update()
    if (failed) throw new Error('This device could not be removed from every room')
  }

  async leave() {
    const main = this.open.get(this.owner.key)
    // The main one removes this device from every room. Without it, other members hear it from here.
    if (main) await main.dismiss()
    else for (const room of this.app.rooms.values()) if (room.me) await room.leave().catch(() => {})
    this.erase()
  }

  erase() {
    if (this.erased) return
    this.erased = true
    this.net.io.event({ e: 'unlinked' })
    // Go quiet now. The app deletes the files and starts again with a new identity.
    this.net.leave(HOME)
    for (const id of [...this.app.rooms.keys()]) this.app.forget(id).catch(() => {})
  }

  close() {
    this.pairing?.end()
  }
}

// One-time code, numbers on both screens, then a lasting link. A scanned code also holds the
// key of the device that shows it, and nobody else is accepted (expected). The device that
// gives nothing away does not have to be asked (auto). The other one always asks its person.
class Pairing {
  constructor(devices, code, display, device, expected, auto) {
    this.devices = devices
    this.net = devices.net
    this.name = display
    this.device = device
    this.expected = expected
    this.auto = auto
    this.psk = hash(code, 'sandio/link-psk/v1')
    this.topic = hash(code, 'sandio/link-topic/v1')
    this.timer = setTimeout(() => this.end(), 600000)
    this.net.join(PAIR, { inviteTopic: this.topic, join: s => this.listen(s) })
    if (expected) this.net.seek(expected, true)
  }

  event(state, more) {
    this.net.io.event({ e: 'pair', state, ...more })
  }

  listen({ conn, mux, peer, hold, pin }) {
    if (this.expected && this.expected !== peer) return
    const spec = { protocol: 'sandio/link/1', id: this.topic }
    pair(mux, spec, () => {
      if (this.ended || conn.destroying) return
      const proof = new Proof(conn, this.psk)
      let stage = 'proof'
      const channel = mux.createChannel({
        ...spec, handshake: c.raw,
        onopen: data => {
          if (this.ended || !proof.accept(data)) return channel.close()
          stage = 'hello'
          json(channel, { t: 'hello', nonce: proof.nonce, device: this.device, name: this.name })
        },
        onclose: () => {
          if (this.channel === channel) this.lost()
        },
        messages: [{ onmessage: data => {
          try {
            if (this.ended || data.length > 1024) return channel.close()
            const msg = JSON.parse(b4a.toString(data))
            if (msg?.t === 'no' && this.channel === channel) return this.end()
            if (msg?.t !== stage || typeof stage !== 'string') return channel.close()
            if (stage === 'hello') {
              // The first one to prove the code gets the numbers. A wrong one ends the code.
              if (this.channel || msg.device !== !this.device || !name(msg.name) ||
                  !proof.reveal(msg.nonce)) return channel.close()
              stage = 'approved'
              hold(120000)
              pin(true)
              this.pin = pin
              this.conn = conn
              clearTimeout(this.waiting)
              this.channel = channel
              this.peer = { key: peer, name: msg.name }
              // From now on the code only works for this device.
              if (!this.expected) this.net.seek(peer, true)
              this.expected = peer
              this.event('check', { name: msg.name, check: hex(proof.check) })
              if (this.auto) this.answer(true)
            } else if (stage === 'approved') {
              this.remote = true
              stage = this.device ? 'welcome' : null
              this.finish()
            } else {
              if (!this.approved || !key(msg.topic) || !name(msg.name)) return channel.close()
              const { devices } = this
              devices.owner = { key: peer, topic: msg.topic }
              devices.app.name = msg.name
              this.net.io.event({ e: 'owner', ...devices.owner, name: msg.name })
              this.done()
            }
          } catch {
            channel.close()
          }
        } }]
      })
      channel?.open(proof.handshake)
    })
  }

  // The connection broke, for example because a faster one took its place on the other side.
  // The same device may prove the code again. Its numbers are new, so nothing stays approved.
  lost() {
    this.channel = null
    this.approved = false
    this.remote = false
    this.losses = (this.losses || 0) + 1
    if (this.ended) return
    if (this.losses > 5) return this.end()
    clearTimeout(this.waiting)
    this.waiting = setTimeout(() => this.end(), 30000)
  }

  answer(yes) {
    if (!yes) return this.end()
    if (this.approved || !this.channel) return
    this.approved = true
    json(this.channel, { t: 'approved' })
    this.finish()
  }

  finish() {
    if (this.device || !this.approved || !this.remote) return
    const { devices, peer } = this
    devices.list = [...devices.list.filter(d => d.key !== peer.key), peer]
    devices.save()
    json(this.channel, { t: 'welcome', topic: devices.topic, name: devices.app.name })
    this.done()
  }

  done() {
    this.devices.used = true
    this.devices.update()
    this.event('done', { name: this.peer.name })
    this.end(true)
  }

  end(linked = false) {
    if (this.ended) return
    this.ended = true
    clearTimeout(this.timer)
    clearTimeout(this.waiting)
    this.devices.pairing = null
    if (this.expected) this.net.seek(this.expected, false)
    // The connection now belongs to the linked devices. Do not drop it with the code.
    // The last message has to arrive before a better connection may take over.
    if (linked) setTimeout(this.pin, 3000, false)
    if (linked || !this.channel) this.net.leave(PAIR, linked)
    else {
      json(this.channel, { t: 'no' })
      this.channel.close()
      Promise.race([this.conn.flush(), new Promise(resolve => setTimeout(resolve, 1000))]).catch(() => {})
        .then(() => this.devices.pairing || this.net.leave(PAIR))
    }
    if (!linked) this.event('ended')
  }
}

// Keeps the rooms on a linked device the same as on the main one.
class Session {
  constructor(devices, conn, mux, peer) {
    this.devices = devices
    this.app = devices.app
    this.conn = conn
    this.peer = peer
    this.wanted = new Map()
    this.work = Promise.resolve()
    const channel = mux.createChannel({
      protocol, id: bytes(devices.topic),
      onopen: () => {
        devices.open.get(peer)?.channel.close()
        devices.open.set(peer, this)
        this.offer()
      },
      onclose: () => {
        if (devices.open.get(peer) === this) devices.open.delete(peer)
        clearTimeout(this.retry)
        this.closed?.()
      },
      messages: [{ onmessage: data => this.receive(data) }]
    })
    if (!channel) return
    this.channel = channel
    channel.open()
  }

  current() {
    return this.devices.open.get(this.peer) === this && !this.conn.destroying &&
      this.devices.peers.includes(this.peer)
  }

  offer() {
    const { devices, app } = this
    if (devices.owner || !this.current()) return
    const rooms = []
    for (const r of app.rooms.values()) {
      if (r.me?.key === devices.net.key) {
        rooms.push({ id: r.id, name: r.meta.name, secret: r.secret, key: r.key, enc: r.enc })
      }
    }
    const list = { t: 'rooms', ids: [...app.known], rooms }
    // Names change in the log. Only a different set of rooms matters here.
    const same = JSON.stringify([list.ids, rooms.map(r => r.key)])
    if (same === this.sent) return
    this.sent = same
    json(this.channel, list)
    return Promise.race([this.conn.flush(), new Promise(resolve => setTimeout(resolve, 1000))])
  }

  receive(data) {
    try {
      if (!this.current() || data.length > 65536) return this.channel.close()
      const msg = JSON.parse(b4a.toString(data))
      if (msg?.t === 'unlinked') {
        this.channel.close()
        const { devices, peer } = this
        if (devices.owner) devices.erase()
        else devices.unlink(peer).catch(() => {})
        return
      }
      const step = this.devices.owner
        ? { rooms: () => this.rooms(msg), added: () => this.added(msg) }[msg?.t]
        : { writer: () => this.writer(msg) }[msg?.t]
      if (!step || this.queued >= 64) return this.channel.close()
      this.queued = (this.queued || 0) + 1
      this.work = this.work.then(() => {
        this.queued--
        return this.current() && step()
      }).catch(() => this.channel.close())
    } catch {
      this.channel.close()
    }
  }

  // On the main device: put the other one's writer in the log.
  async writer({ id, key: community, writer, sig }) {
    const room = this.app.rooms.get(id)
    if (!room?.me || room.key !== community) return
    const has = () => room.me?.devices?.some(d => d.key === this.peer && d.writer === writer)
    if (!has()) {
      const { name } = this.devices.list.find(d => d.key === this.peer)
      await room.write({ t: 'device.add', key: this.peer, name, writer, sig }).catch(() => {})
    }
    if (has() && this.current()) json(this.channel, { t: 'added', id })
  }

  // On the linked device: ask for what is missing, forget what the main one has left.
  async rooms({ ids, rooms }) {
    const { app } = this
    if (!Array.isArray(ids) || !Array.isArray(rooms) || ids.length > 64 || rooms.length > 64 ||
        !ids.every(roomId) || !rooms.every(r => roomId(r?.id) && name(r.name) && secret(r.secret) &&
          key(r.key) && key(r.enc))) throw new Error('Invalid rooms')
    this.wanted = new Map(rooms.map(r => [r.id, r]))
    for (const r of [...app.rooms.values()]) {
      const next = this.wanted.get(r.id)
      if (!ids.includes(r.id) || (next && next.key !== r.key)) await app.forget(r.id)
    }
    this.ask()
  }

  ask() {
    clearTimeout(this.retry)
    if (!this.current()) return
    for (const { id, key } of this.wanted.values()) {
      if (this.app.rooms.get(id)?.me) continue
      json(this.channel, { t: 'writer', id, key, ...signDevice(this.app.net, key, this.peer) })
    }
  }

  async added({ id }) {
    const saved = this.wanted.get(id)
    if (!saved || this.app.rooms.get(id)?.me) return
    const { conn, peer } = this
    await this.app.attach(saved, { conn, peer, current: () => this.current(), close() {} })
    if (!this.app.rooms.get(id)?.me && this.current()) this.retry = setTimeout(() => this.ask(), 5000)
  }

  // Resolves when the other end has heard it, or is too slow to matter.
  dismiss() {
    return new Promise(resolve => {
      const timer = setTimeout(resolve, 2000)
      this.closed = () => {
        clearTimeout(timer)
        resolve()
      }
      json(this.channel, { t: 'unlinked' })
    })
  }
}

module.exports = Devices
