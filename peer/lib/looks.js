const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, bytes, key, rank, person } = require('./rules')
const { Carrier, picture } = require('./carrier')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

const protocol = 'sandio/look/1'
const KINDS = ['icon', 'banner']
const LIMIT = 3 * 1024 * 1024
const DAY = 86400000

function payload(community, { kind, ts, hash, size }) {
  return b4a.from(JSON.stringify([protocol, community, kind, ts, hash, size]))
}

function record(kind, r) {
  if (!r || typeof r !== 'object' || !Number.isSafeInteger(r.ts) || r.ts < 0 || r.ts > Date.now() + DAY ||
      !key(r.hash) || !Number.isSafeInteger(r.size) || r.size < 0 || r.size > LIMIT ||
      !key(r.by) || typeof r.sig !== 'string' || !/^[0-9a-f]{128}$/.test(r.sig)) return null
  return { kind, ts: r.ts, hash: r.hash, size: r.size, by: r.by, sig: r.sig }
}

// A room's icon and banner. Members pass them on directly, so older versions of Sandio
// can stay in the room: anything new in the log would split them from the others.
class Looks {
  constructor(room) {
    this.room = room
    this.net = room.app.net
    this.now = { icon: null, banner: null }
    this.sessions = new Set()
    this.getting = new Map()
    this.dir = room.app.home && path.join(room.app.home, 'looks', room.id)
    this.load()
  }

  load() {
    if (!this.dir) return
    try {
      const saved = JSON.parse(fs.readFileSync(path.join(this.dir, 'look.json'), 'utf8'))
      for (const kind of KINDS) {
        const r = record(kind, saved[kind])
        if (r && this.signed(r) && (!r.size || fs.existsSync(this.file(r)))) this.now[kind] = r
      }
    } catch {
      // Nothing saved yet. Other members have it.
    }
    this.emit()
  }

  file(r) {
    return path.join(this.dir, r.kind + '-' + r.hash.slice(0, 32))
  }

  emit() {
    const [icon, banner] = KINDS.map(kind => this.now[kind]?.size ? this.file(this.now[kind]) : null)
    const now = JSON.stringify([icon, banner])
    if (this.last === now || (!this.last && !icon && !banner)) return
    this.last = now
    this.room.emit({ e: 'look', icon, banner })
  }

  signed(r) {
    return !!this.room.key && crypto.verify(payload(this.room.key, r), bytes(r.sig), bytes(r.by))
  }

  allowed(r) {
    return rank(person(this.room.meta, r.by)?.role) >= 2
  }

  newer(r) {
    const old = this.now[r.kind]
    return !old || r.ts > old.ts || (r.ts === old.ts && r.sig > old.sig)
  }

  sign(kind, ts, hash, size) {
    const r = { kind, ts, hash, size, by: this.net.key }
    r.sig = hex(crypto.sign(payload(this.room.key, r), this.net.keyPair.secretKey))
    return r
  }

  // data null takes the picture away. The app passes large ones as a file, which ends here.
  set(kind, data, file) {
    if (!KINDS.includes(kind)) throw new Error('Invalid picture')
    const buf = picture(data, file, LIMIT, fs)
    if (rank(this.room.me?.role) < 2) throw new Error('Only the owner and admins can change this')
    const ts = Math.max(Date.now(), (this.now[kind]?.ts ?? 0) + 1)
    this.put(this.sign(kind, ts, hex(crypto.hash(buf)), buf.length), buf)
  }

  put(r, data) {
    if (!this.dir) throw new Error('Nowhere to save the picture')
    const old = this.now[r.kind]
    fs.mkdirSync(this.dir, { recursive: true })
    if (r.size && data) {
      const temp = this.file(r) + '.part'
      fs.writeFileSync(temp, data)
      fs.renameSync(temp, this.file(r))
    }
    this.now[r.kind] = r
    const temp = path.join(this.dir, 'look.part')
    fs.writeFileSync(temp, JSON.stringify(this.now))
    fs.renameSync(temp, path.join(this.dir, 'look.json'))
    this.emit()
    if (old?.size && old.hash !== r.hash) fs.rmSync(this.file(old), { force: true })
    for (const s of this.sessions) s.offer()
  }

  // Runs on every change of members. A picture stays when the admin who chose it goes,
  // but people who join later only trust a current admin. So one of them signs it again.
  refresh() {
    if (this.closed || !this.room.key) return
    if (rank(this.room.me?.role) >= 2) {
      for (const kind of KINDS) {
        const r = this.now[kind]
        if (r && !this.allowed(r)) this.put(this.sign(kind, r.ts + 1, r.hash, r.size))
      }
    }
    for (const s of this.sessions) s.consider()
  }

  attach(conn, mux) {
    const spec = { protocol, id: this.room.topic.memberTopic }
    const start = () => {
      if (!this.closed && !conn.destroying) new Session(this, conn, mux, spec)
    }
    mux.pair(spec, start)
    start()
  }

  close(forget) {
    this.closed = true
    for (const s of this.sessions) s.channel.close()
    if (forget && this.dir) fs.rmSync(this.dir, { recursive: true, force: true })
  }
}

class Session extends Carrier {
  constructor(looks, conn, mux, spec) {
    super(looks, conn, mux, spec, 4096)
    this.theirs = {}
  }

  offer() {
    const text = JSON.stringify(this.owner.now)
    if (this.sent === text) return
    this.sent = text
    this.json({ t: 'have', ...this.owner.now })
  }

  receive(msg) {
    if (msg?.t === 'have') {
      for (const kind of KINDS) this.theirs[kind] = record(kind, msg[kind])
      return this.consider()
    }
    const mine = KINDS.includes(msg?.kind) && this.owner.now[msg.kind]
    if (msg?.t !== 'want' || this.out.length >= 2) return false
    // It may have changed since this end offered it. The new offer is on its way.
    if (!mine || !mine.size || mine.hash !== msg.hash) return
    this.send(fs.readFileSync(this.owner.file(mine)))
  }

  consider() {
    const looks = this.owner
    if (looks.closed || this.want) return
    for (const kind of KINDS) {
      const r = this.theirs[kind]
      if (!r || !looks.newer(r) || !looks.allowed(r) || !looks.signed(r)) continue
      const old = looks.now[kind]
      if (!r.size || (old?.size && old.hash === r.hash)) looks.put(r)
      else if (!looks.getting.has(r.hash)) return this.ask(r, { kind })
    }
  }

  got(r, data) {
    // The admin may have lost the role meanwhile, or a newer picture may have arrived.
    if (this.owner.newer(r) && this.owner.allowed(r)) this.owner.put(r, data)
  }
}

module.exports = Looks
