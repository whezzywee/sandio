const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex } = require('./rules')

const CHUNK = 32 * 1024

// Brings small signed files from one member to another, one at a time, beside the log.
// The owner has sessions (Set), getting (Map of hashes on their way) and closed.
// A subclass has offer(), receive(msg), consider() and got(record, data).
class Carrier {
  constructor(owner, conn, mux, spec, most) {
    this.owner = owner
    this.most = most
    this.out = []
    const channel = mux.createChannel({
      ...spec,
      onopen: () => {
        owner.sessions.add(this)
        this.offer()
      },
      onclose: () => {
        owner.sessions.delete(this)
        this.finish()
        for (const s of owner.sessions) s.consider()
      },
      ondrain: () => this.pump(),
      messages: [{ onmessage: data => this.guard(() => data.length <= most && this.receive(JSON.parse(b4a.toString(data)))) },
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

  ask(r, message) {
    this.owner.getting.set(r.hash, this)
    this.want = r
    this.parts = []
    this.size = 0
    this.wait()
    this.json({ t: 'want', ...message, hash: r.hash })
  }

  wait() {
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.channel.close(), 60000)
  }

  finish() {
    clearTimeout(this.timer)
    if (this.want) this.owner.getting.delete(this.want.hash)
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
    this.got(r, all)
    this.consider()
  }

  send(data) {
    this.out.push({ data, at: 0 })
    this.pump()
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

// What the app sends: base64, or for anything larger a file, which ends here.
function picture(data, file, limit, fs) {
  if (file !== undefined) {
    if (typeof file !== 'string' || data !== null) throw new Error('Invalid picture')
    try {
      if (fs.statSync(file).size > limit) throw new Error('This picture is too large')
      data = fs.readFileSync(file)
    } finally {
      fs.rmSync(file, { force: true })
    }
  } else if (data !== null && typeof data !== 'string') throw new Error('Invalid picture')
  const buf = data === null ? b4a.alloc(0) : typeof data === 'string' ? b4a.from(data, 'base64') : data
  if (buf.length > limit || (data !== null && !buf.length)) throw new Error('This picture is too large')
  return buf
}

module.exports = { Carrier, picture }
