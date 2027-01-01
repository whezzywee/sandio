const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, bytes, key, rank, person } = require('./rules')
const { Carrier, picture } = require('./carrier')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

const protocol = 'sandio/emoji/1'
const LIMIT = 512 * 1024
const ROOM = 150 // Emojis that a room can have.
const EACH = 300 // Records of one person, so nobody can fill everyone's disk.
const DAY = 86400000
const valid = name => typeof name === 'string' && /^[a-z0-9_]{2,32}$/.test(name)

function payload(community, { name, of, ts, hash, size }) {
  return b4a.from(JSON.stringify([protocol, community, name, of, ts, hash, size]))
}

function record(r) {
  if (!r || typeof r !== 'object' || !valid(r.name) || !key(r.of) || !key(r.by) ||
      !Number.isSafeInteger(r.ts) || r.ts < 0 || r.ts > Date.now() + DAY || !key(r.hash) ||
      !Number.isSafeInteger(r.size) || r.size < 0 || r.size > LIMIT ||
      typeof r.sig !== 'string' || !/^[0-9a-f]{128}$/.test(r.sig)) return null
  return { name: r.name, of: r.of, ts: r.ts, hash: r.hash, size: r.size, by: r.by, sig: r.sig }
}

// A room's own emojis. Anyone in the room adds some, and takes their own away again.
// Moderators can take away those of people below them. Like the room's pictures they
// travel beside the log, so an older Sandio stays in the room and shows their names.
//
// Every record belongs to one person ("of"), so two people can't undo each other's.
// Everyone ends up with the same records, and with them the same emojis.
class Emojis {
  constructor(room) {
    this.room = room
    this.net = room.app.net
    this.all = new Map()
    this.sessions = new Set()
    this.getting = new Map()
    this.dir = room.app.home && path.join(room.app.home, 'emojis', room.id)
    this.load()
  }

  load() {
    if (!this.dir) return
    try {
      const saved = JSON.parse(fs.readFileSync(path.join(this.dir, 'emojis.json'), 'utf8'))
      for (const one of Array.isArray(saved) ? saved.slice(0, 5000) : []) {
        const r = record(one)
        if (r && this.signed(r) && (!r.size || fs.existsSync(this.file(r.hash)))) this.all.set(this.id(r), r)
      }
    } catch {
      // Nothing saved yet. Other members have them.
    }
  }

  file(hash) {
    return path.join(this.dir, hash.slice(0, 40))
  }

  // One place for what a person did, and one for what each moderator did to it.
  id(r) {
    const by = person(this.room.meta, r.by)?.key ?? r.by
    return r.of + r.name + (by === r.of ? '' : by)
  }

  signed(r) {
    return !!this.room.key && crypto.verify(payload(this.room.key, r), bytes(r.sig), bytes(r.by))
  }

  allowed(r) {
    const by = person(this.room.meta, r.by)
    if (!by) return false
    if (by.key === r.of) return true
    return !r.size && rank(by.role) >= 1 && rank(by.role) > rank(person(this.room.meta, r.of)?.role)
  }

  newer(r) {
    const old = this.all.get(this.id(r))
    return !old || r.ts > old.ts || (r.ts === old.ts && r.sig > old.sig)
  }

  welcome(r) {
    if (!this.newer(r) || !this.allowed(r) || !this.signed(r)) return false
    if (this.all.has(this.id(r))) return true
    let n = 0
    for (const o of this.all.values()) if (o.by === r.by) n++
    return n < EACH
  }

  // What everyone sees. The first one with a name keeps it.
  shown() {
    const gone = new Map()
    for (const r of this.all.values()) {
      if (r.size || !this.allowed(r)) continue
      const at = r.of + r.name
      gone.set(at, Math.max(gone.get(at) ?? 0, r.ts))
    }
    const first = new Map()
    for (const r of this.all.values()) {
      if (!r.size || !this.allowed(r) || (gone.get(r.of + r.name) ?? -1) >= r.ts) continue
      const old = first.get(r.name)
      if (!old || r.ts < old.ts || (r.ts === old.ts && r.of < old.of)) first.set(r.name, r)
    }
    return [...first.values()].sort((a, b) => a.ts - b.ts || (a.name < b.name ? -1 : 1)).slice(0, ROOM)
  }

  emit() {
    const list = this.shown().map(r => ({ name: r.name, by: r.of, file: this.file(r.hash) }))
    const now = JSON.stringify(list)
    if (this.last === now || (!this.last && !list.length)) return
    this.last = now
    this.room.emit({ e: 'emojis', list })
  }

  sign(name, of, ts, hash, size) {
    const r = { name, of, ts, hash, size, by: this.net.key }
    r.sig = hex(crypto.sign(payload(this.room.key, r), this.net.keyPair.secretKey))
    return r
  }

  add(name, data, file) {
    const { me } = this.room
    const buf = picture(data, file, LIMIT, fs)
    if (!valid(name)) throw new Error('Use 2 to 32 letters, numbers or _ for the name')
    if (!me) throw new Error('Not a member')
    if (!buf.length) throw new Error('Invalid picture')
    const shown = this.shown()
    const old = shown.find(r => r.name === name)
    if (old && old.of !== me.key) throw new Error('This room already has an emoji with this name')
    if (!old && shown.length >= ROOM) throw new Error('This room has enough emojis. Remove one first')
    const r = this.sign(name, me.key, this.after(name, me.key), hex(crypto.hash(buf)), buf.length)
    if (!this.welcome(r)) throw new Error('You have added enough emojis')
    this.put(r, buf)
  }

  remove(name) {
    const { me } = this.room
    const old = this.shown().find(r => r.name === name)
    if (!old) return
    const r = this.sign(name, old.of, this.after(name, old.of), hex(crypto.hash(b4a.alloc(0))), 0)
    if (!me || !this.allowed(r)) throw new Error('Only the person who added it or a moderator can remove it')
    this.put(r)
  }

  after(name, of) {
    let ts = Date.now()
    for (const r of this.all.values()) if (r.name === name && r.of === of) ts = Math.max(ts, r.ts + 1)
    return ts
  }

  put(r, data) {
    if (!this.dir) throw new Error('Nowhere to save the emoji')
    fs.mkdirSync(this.dir, { recursive: true })
    if (data) {
      const temp = this.file(r.hash) + '.part'
      fs.writeFileSync(temp, data)
      fs.renameSync(temp, this.file(r.hash))
    }
    const id = this.id(r)
    const old = this.all.get(id)
    this.all.set(id, r)
    const temp = path.join(this.dir, 'emojis.part')
    fs.writeFileSync(temp, JSON.stringify([...this.all.values()]))
    fs.renameSync(temp, path.join(this.dir, 'emojis.json'))
    this.emit()
    if (old?.size && ![...this.all.values()].some(o => o.size && o.hash === old.hash)) fs.rmSync(this.file(old.hash), { force: true })
    for (const s of this.sessions) s.offer()
  }

  // Runs on every change of members. Emojis stay when the person who added them goes,
  // but others only trust members. So an admin who has them takes them over.
  refresh() {
    if (this.closed || !this.room.key || !this.room.meta) return
    const { me, meta } = this.room
    if (rank(me?.role) >= 2) {
      for (const r of [...this.all.values()]) {
        if (!r.size || person(meta, r.of) || !fs.existsSync(this.file(r.hash))) continue
        this.all.delete(this.id(r))
        if (this.shown().some(o => o.name === r.name)) continue
        const own = this.sign(r.name, me.key, this.after(r.name, me.key), r.hash, r.size)
        if (this.welcome(own)) this.put(own)
      }
    }
    this.emit()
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
  constructor(emojis, conn, mux, spec) {
    super(emojis, conn, mux, spec, 64 * 1024)
    this.theirs = new Map()
    this.sent = new Set()
  }

  // Only what this member hasn't heard yet, in messages of a normal size.
  offer() {
    const news = [...this.owner.all.values()].filter(r => !this.sent.has(r.sig))
    for (let i = 0; i < news.length; i += 100) {
      const list = news.slice(i, i + 100)
      for (const r of list) this.sent.add(r.sig)
      this.json({ t: 'have', list })
    }
  }

  receive(msg) {
    if (msg?.t === 'have') {
      if (!Array.isArray(msg.list) || msg.list.length > 100) return false
      for (const one of msg.list) {
        const r = record(one)
        if (!r) continue
        const at = r.of + r.name + r.by
        const old = this.theirs.get(at)
        if (!old && this.theirs.size >= 5000) return false
        if (!old || r.ts >= old.ts) this.theirs.set(at, r)
      }
      return this.consider()
    }
    if (msg?.t !== 'want' || !key(msg.hash) || this.out.length >= 2) return false
    for (const r of this.owner.all.values()) {
      if (r.size && r.hash === msg.hash) return this.send(fs.readFileSync(this.owner.file(r.hash)))
    }
    // It went away meanwhile. An empty answer isn't possible, so start over.
    return false
  }

  consider() {
    const emojis = this.owner
    if (emojis.closed || this.want || !this.channel || this.channel.closed) return
    for (const [at, r] of this.theirs) {
      if (!emojis.allowed(r)) continue // The log may not say yet who they are.
      if (!emojis.welcome(r)) {
        this.theirs.delete(at)
        continue
      }
      if (!r.size || fs.existsSync(emojis.file(r.hash))) {
        this.theirs.delete(at)
        emojis.put(r)
      } else if (!emojis.getting.has(r.hash)) return this.ask(r)
    }
  }

  got(r, data) {
    this.theirs.delete(r.of + r.name + r.by)
    if (this.owner.welcome(r)) this.owner.put(r, data)
  }
}

module.exports = Emojis
