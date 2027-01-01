const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, bytes, key, rank, person } = require('./rules')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

const protocol = 'sandio/look/1'
const KINDS = ['icon', 'banner']
const LIMIT = 3 * 1024 * 1024
const CHUNK = 32 * 1024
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
    if (!KINDS.includes(kind) || (data !== null && typeof data !== 'string')) throw new Error('Invalid picture')
    if (file !== undefined) {
      if (typeof file !== 'string' || data !== null) throw new Error('Invalid picture')
      try {
        if (fs.statSync(file).size > LIMIT) throw new Error('This picture is too large')
        data = fs.readFileSync(file)
      } finally {
        fs.rmSync(file, { force: true })
      }
    }
    if (rank(this.room.me?.role) < 2) throw new Error('Only the owner and admins can change this')
    const buf = data === null ? b4a.alloc(0) : typeof data === 'string' ? b4a.from(data, 'base64') : data
    if (buf.length > LIMIT || (data !== null && !buf.length)) throw new Error('This picture is too large')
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

class Session {
  constructor(looks, conn, mux, spec) {
    this.looks = looks
    this.theirs = {}
    this.out = []
    const channel = mux.createChannel({
      ...spec,
      onopen: () => {
        looks.sessions.add(this)
        this.offer()
      },
      onclose: () => {
        looks.sessions.delete(this)
        this.finish()
        for (const s of looks.sessions) s.consider()
      },
      ondrain: () => this.pump(),
      messages: [{ onmessage: data => this.guard(() => this.receive(data)) },
        { onmessage: data => this.guard(() => this.chunk(data)) }]
    })
    if (!channel) return
    this.channel = channel
    channel.open()
  }

  guard(run) {
    if (this.channel.closed) return
    try {
      if (run() !== false) return
    } catch {
      // A bad message, or no space left on this disk.
    }
    this.channel.close()
  }

  json(value) {
    this.channel.messages[0].send(b4a.from(JSON.stringify(value)))
  }

  offer() {
    const text = JSON.stringify(this.looks.now)
    if (this.sent === text) return
    this.sent = text
    this.json({ t: 'have', ...this.looks.now })
  }

  receive(data) {
    if (data.length > 4096) return false
    const msg = JSON.parse(b4a.toString(data))
    if (msg?.t === 'have') {
      for (const kind of KINDS) this.theirs[kind] = record(kind, msg[kind])
      return this.consider()
    }
    const mine = KINDS.includes(msg?.kind) && this.looks.now[msg.kind]
    if (msg?.t !== 'want' || this.out.length >= 2) return false
    // It may have changed since this end offered it. The new offer is on its way.
    if (!mine || !mine.size || mine.hash !== msg.hash) return
    this.out.push({ data: fs.readFileSync(this.looks.file(mine)), at: 0 })
    this.pump()
  }

  consider() {
    const { looks } = this
    if (looks.closed || this.want) return
    for (const kind of KINDS) {
      const r = this.theirs[kind]
      if (!r || !looks.newer(r) || !looks.allowed(r) || !looks.signed(r)) continue
      const old = looks.now[kind]
      if (!r.size || (old?.size && old.hash === r.hash)) {
        looks.put(r)
      } else if (!looks.getting.has(r.hash)) {
        looks.getting.set(r.hash, this)
        this.want = r
        this.parts = []
        this.size = 0
        this.wait()
        this.json({ t: 'want', kind, hash: r.hash })
        return
      }
    }
  }

  wait() {
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.channel.close(), 60000)
  }

  finish() {
    clearTimeout(this.timer)
    if (this.want) this.looks.getting.delete(this.want.hash)
    this.want = this.parts = null
  }

  chunk(data) {
    const r = this.want
    if (!r || !data.length) return false
    this.size += data.length
    if (this.size > r.size) return false
    this.parts.push(b4a.from(data))
    if (this.size < r.size) return this.wait()
    const all = b4a.concat(this.parts)
    this.finish()
    if (hex(crypto.hash(all)) !== r.hash) return false
    // The admin may have lost the role meanwhile, or a newer picture may have arrived.
    if (this.looks.newer(r) && this.looks.allowed(r)) this.looks.put(r, all)
    this.consider()
  }

  // Small pieces that wait for the connection, so voice on it keeps going.
  pump() {
    while (this.out.length && !this.channel.closed && this.channel.drained) {
      const next = this.out[0]
      const part = next.data.subarray(next.at, next.at + CHUNK)
      next.at += part.length
      if (next.at === next.data.length) this.out.shift()
      this.channel.messages[1].send(part)
    }
  }
}

module.exports = Looks
