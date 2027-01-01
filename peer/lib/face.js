const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, bytes, key } = require('./rules')
const { Carrier } = require('./carrier')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

const protocol = 'sandio/profile/1'
const LIMIT = 8 * 1024 * 1024
const DAY = 86400000

// A person's picture and banner are the same on all their devices, whatever room each one
// has open. The newest change wins. The file belongs to the app, which also checks it.
class Face {
  constructor(devices) {
    this.devices = devices
    this.sessions = new Set()
    this.getting = new Map()
    this.now = null
  }

  set({ file, changed }) {
    if (typeof file !== 'string' || !Number.isSafeInteger(changed) || changed < 0) throw new Error('Invalid profile')
    const data = fs.readFileSync(file)
    if (!data.length || data.length > LIMIT) throw new Error('Invalid profile')
    this.now = { file, ts: changed, hash: hex(crypto.hash(data)), size: data.length }
    for (const s of this.sessions) {
      s.offer()
      s.consider()
    }
  }

  attach(conn, mux, peer) {
    const spec = { protocol, id: bytes(this.devices.topic) }
    const start = () => {
      if (!conn.destroying && this.devices.peers.includes(peer)) new Session(this, conn, mux, spec)
    }
    mux.pair(spec, start)
    start()
  }
}

class Session extends Carrier {
  constructor(face, conn, mux, spec) {
    super(face, conn, mux, spec, 1024)
  }

  offer() {
    const { now } = this.owner
    if (!now || this.told === now.hash) return
    this.told = now.hash
    this.json({ t: 'have', ts: now.ts, hash: now.hash, size: now.size })
  }

  receive(msg) {
    if (msg.t === 'want') {
      const { now } = this.owner
      if (now?.hash !== msg.hash || this.out.length) return
      const data = fs.readFileSync(now.file)
      // It changed this very moment. The next offer names the new one.
      if (data.length === now.size) this.send(data)
      return
    }
    if (msg.t !== 'have' || !key(msg.hash) || !Number.isSafeInteger(msg.ts) || msg.ts < 0 || msg.ts > Date.now() + DAY ||
        !Number.isSafeInteger(msg.size) || msg.size < 1 || msg.size > LIMIT) return false
    this.theirs = { ts: msg.ts, hash: msg.hash, size: msg.size }
    this.consider()
  }

  // A profile that was never changed has no time. Then the main device decides.
  consider() {
    const { owner, theirs, want } = this
    const { now, devices } = owner
    if (!theirs || want || owner.getting.has(theirs.hash) || this.channel.closed) return
    if (now && !(theirs.ts > now.ts || (theirs.ts === 0 && now.ts === 0 && devices.owner && theirs.hash !== now.hash))) return
    this.ask(theirs, {})
  }

  got({ ts }, data) {
    const { app, net } = this.owner.devices
    this.theirs = null
    if (!app.home) return
    const file = path.join(app.home, 'profile.new')
    fs.writeFileSync(file, data)
    net.io.event({ e: 'profile', file, changed: Math.max(1, ts) })
  }
}

module.exports = Face
