const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, bytes, key, name, unsafe, rank, person } = require('./rules')
const { Carrier } = require('./carrier')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

const protocol = 'sandio/extras/1'
const ROLES = 25
const EACH = 1000 // Records of one person, so nobody can fill everyone's disk.
const ICON = 32000
const DAY = 86400000
const MESSAGE = 60000

const roleId = s => typeof s === 'string' && /^[0-9a-f]{16}$/.test(s)
const line = s => typeof s === 'string' && s.length <= 160 && [...s].length <= 80 && s === s.trim() && !unsafe.test(s)
// A picture, or an emoji that is typed.
const icon = s => typeof s === 'string' && (s.startsWith('b64:')
  ? s.length <= ICON && /^b64:[A-Za-z0-9+/]+={0,2}$/.test(s) : s.length <= 24 && line(s))

// Each kind says what a value may be and who may set it. Undefined means invalid.
const KINDS = {
  role: {
    id: roleId,
    value: v => v === null ? null : v && name(v.name) && Number.isInteger(v.color) && v.color >= 0 &&
      v.color <= 0xffffff && icon(v.icon) && Number.isSafeInteger(v.at) && v.at >= 0
      ? { name: v.name, color: v.color, icon: v.icon, at: v.at } : undefined,
    allowed: by => rank(by.role) >= 2
  },
  member: {
    id: key,
    value: v => Array.isArray(v) && v.length <= 10 && v.every(roleId) ? [...new Set(v)] : undefined,
    allowed: by => rank(by.role) >= 2
  },
  voice: {
    id: s => /^[A-Za-z0-9_-]{1,64}$/.test(s),
    value: v => line(v) ? v : undefined,
    allowed: () => true
  },
  status: {
    id: key,
    value: v => line(v) ? v : undefined,
    allowed: (by, id) => by.key === id
  }
}

function parts(k) {
  const at = typeof k === 'string' ? k.indexOf(':') : -1
  const kind = at > 0 && Object.hasOwn(KINDS, k.slice(0, at)) ? KINDS[k.slice(0, at)] : null
  return kind && kind.id(k.slice(at + 1)) ? [kind, k.slice(at + 1)] : null
}

function payload(community, { k, v, ts }) {
  return b4a.from(JSON.stringify([protocol, community, k, v, ts]))
}

function record(r) {
  const at = r && typeof r === 'object' && parts(r.k)
  if (!at || !Number.isSafeInteger(r.ts) || r.ts < 0 || r.ts > Date.now() + DAY || !key(r.by) ||
      typeof r.sig !== 'string' || !/^[0-9a-f]{128}$/.test(r.sig)) return null
  const v = at[0].value(r.v)
  return v === undefined ? null : { k: r.k, v, ts: r.ts, by: r.by, sig: r.sig }
}

// Small things about a room that are nice to have: its own roles and who has them, what a
// voice channel is about, and everyone's status. None of it gives anybody any rights. Like
// the emojis it travels beside the log, so an older Sandio stays in the room without it.
// For each thing the newest change wins.
class Extras {
  constructor(room) {
    this.room = room
    this.net = room.app.net
    this.all = new Map()
    this.sessions = new Set()
    this.dir = room.app.home && path.join(room.app.home, 'extras', room.id)
    this.load()
  }

  load() {
    if (!this.dir) return
    try {
      const saved = JSON.parse(fs.readFileSync(path.join(this.dir, 'extras.json'), 'utf8'))
      for (const one of Array.isArray(saved) ? saved.slice(0, 20000) : []) {
        const r = record(one)
        if (r && this.signed(r)) this.all.set(r.k, r)
      }
    } catch {
      // Nothing saved yet. Other members have them.
    }
  }

  signed(r) {
    return !!this.room.key && crypto.verify(payload(this.room.key, r), bytes(r.sig), bytes(r.by))
  }

  allowed(r) {
    const by = person(this.room.meta, r.by)
    const [kind, id] = parts(r.k)
    return !!by && kind.allowed(by, id)
  }

  newer(r) {
    const old = this.all.get(r.k)
    return !old || r.ts > old.ts || (r.ts === old.ts && r.sig > old.sig)
  }

  welcome(r) {
    if (!this.newer(r) || !this.allowed(r) || !this.signed(r)) return false
    if (this.all.has(r.k)) return true
    let n = 0
    for (const o of this.all.values()) if (o.by === r.by) n++
    return n < EACH
  }

  // What everyone sees.
  shown() {
    const of = kind => [...this.all.values()].filter(r => r.k.startsWith(kind + ':'))
      .map(r => [r.k.slice(kind.length + 1), r.v])
    const roles = of('role').filter(([, v]) => v).map(([id, v]) => ({ id, ...v }))
      .sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1)).slice(0, ROLES)
    const known = new Set(roles.map(r => r.id))
    return {
      roles,
      given: Object.fromEntries(of('member').map(([id, v]) => [id, v.filter(r => known.has(r))]).filter(([, v]) => v.length)),
      voice: Object.fromEntries(of('voice').filter(([, v]) => v)),
      status: Object.fromEntries(of('status').filter(([, v]) => v))
    }
  }

  emit() {
    const shown = this.shown()
    const now = JSON.stringify(shown)
    if (this.last === now || (!this.last && !this.all.size)) return
    this.last = now
    this.room.emit({ e: 'extras', ...shown })
  }

  set(k, value) {
    const at = parts(k)
    const v = at ? at[0].value(value) : undefined
    if (v === undefined) throw new Error('That doesn’t fit here')
    if (!this.room.me) throw new Error('Not a member')
    if (k.startsWith('role:') && v && !this.all.get(k)?.v && this.shown().roles.length >= ROLES) {
      throw new Error('This room has enough roles. Remove one first')
    }
    const old = this.all.get(k)
    if (!old && (v === '' || v === null)) return
    const r = this.sign(k, v, Math.max(Date.now(), (old?.ts ?? 0) + 1))
    if (!this.welcome(r)) throw new Error('Only the owner and admins can change this')
    this.put([r])
  }

  sign(k, v, ts) {
    const r = { k, v, ts, by: this.net.key }
    r.sig = hex(crypto.sign(payload(this.room.key, r), this.net.keyPair.secretKey))
    return r
  }

  put(list) {
    if (!list.length) return
    if (!this.dir) throw new Error('Nowhere to save this')
    for (const r of list) this.all.set(r.k, r)
    fs.mkdirSync(this.dir, { recursive: true })
    const temp = path.join(this.dir, 'extras.part')
    fs.writeFileSync(temp, JSON.stringify([...this.all.values()]))
    fs.renameSync(temp, path.join(this.dir, 'extras.json'))
    this.emit()
    for (const s of this.sessions) s.offer()
  }

  // Runs on every change of members. People who join later only trust a current admin,
  // so one of them signs again what a former one chose.
  refresh() {
    if (this.closed || !this.room.key || !this.room.meta) return
    const { me } = this.room
    const mine = []
    if (rank(me?.role) >= 2) {
      for (const r of this.all.values()) {
        if (/^(role|member):/.test(r.k) && !this.allowed(r)) mine.push(this.sign(r.k, r.v, r.ts + 1))
      }
    }
    // A new room gets the status that this person has in the others.
    const own = me && 'status:' + me.key
    if (own && !this.all.has(own)) {
      const last = [...this.room.app.rooms.values()].map(r => r !== this.room && r.me && r.extras?.all.get('status:' + r.me.key))
        .filter(r => r).sort((a, b) => b.ts - a.ts)[0]
      if (last?.v) mine.push(this.sign(own, last.v, last.ts))
    }
    this.put(mine)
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

// Everything fits in the messages themselves, so nothing is ever asked for.
class Session extends Carrier {
  constructor(extras, conn, mux, spec) {
    super(extras, conn, mux, spec, 64 * 1024)
    this.theirs = new Map()
    this.sent = new Set()
  }

  // Only what this member hasn't heard yet.
  offer() {
    let list = []
    let size = 0
    const flush = () => {
      if (list.length) this.json({ t: 'have', list })
      list = []
      size = 0
    }
    for (const r of this.owner.all.values()) {
      if (this.sent.has(r.sig)) continue
      this.sent.add(r.sig)
      const n = b4a.byteLength(JSON.stringify(r)) + 1
      if (size + n > MESSAGE) flush()
      list.push(r)
      size += n
    }
    flush()
  }

  receive(msg) {
    if (msg?.t !== 'have' || !Array.isArray(msg.list) || msg.list.length > 1000) return false
    for (const one of msg.list) {
      const r = record(one)
      if (!r) continue
      const old = this.theirs.get(r.k)
      if (!old && this.theirs.size >= 5000) return false
      if (!old || r.ts >= old.ts) this.theirs.set(r.k, r)
    }
    this.consider()
  }

  consider() {
    const extras = this.owner
    if (extras.closed || !this.channel || this.channel.closed) return
    const good = []
    for (const [k, r] of this.theirs) {
      if (!extras.allowed(r)) continue // The log may not say yet who they are.
      this.theirs.delete(k)
      if (extras.welcome(r)) good.push(r)
    }
    extras.put(good)
  }
}

module.exports = Extras
