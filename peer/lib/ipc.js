const b4a = require('b4a')

const MAX_FRAME = 1024 * 1024
const PACKET = 64 * 1024
const VOICE = 1100
const WINDOW = 256 * 1024

function valid(kind, data) {
  if (kind === 1) return data.length > 0 && data.length <= PACKET
  if (kind === 2) return data.length > 0 && data.length <= VOICE && data[0] === 1
  return kind === 3 && Number.isInteger(data) && data > 0 && data <= WINDOW
}

function encode(kind, link, data) {
  if (kind === 0) data = b4a.from(JSON.stringify(data))
  else if (!valid(kind, data)) throw new Error('Invalid packet')
  const size = kind === 0 ? 1 + data.length : kind === 3 ? 9 : 5 + data.length
  if (size > MAX_FRAME) throw new Error('IPC frame too large')
  const buf = b4a.allocUnsafe(4 + size)
  b4a.writeUInt32LE(buf, size, 0)
  buf[4] = kind
  if (kind !== 0) b4a.writeUInt32LE(buf, link, 5)
  if (kind === 3) b4a.writeUInt32LE(buf, data, 9)
  else buf.set(data, kind === 0 ? 5 : 9)
  return buf
}

class Decoder {
  constructor(receive) {
    this.receive = receive
    this.header = b4a.alloc(4)
    this.frame = this.header
    this.offset = 0
  }

  push(chunk) {
    let i = 0
    while (i < chunk.length) {
      const n = Math.min(chunk.length - i, this.frame.length - this.offset)
      this.frame.set(chunk.subarray(i, i + n), this.offset)
      this.offset += n
      i += n
      if (this.offset !== this.frame.length) continue
      this.offset = 0
      if (this.frame === this.header) {
        const size = b4a.readUInt32LE(this.header, 0)
        if (!size || size > MAX_FRAME) throw new Error('Invalid IPC size')
        this.frame = b4a.allocUnsafe(size)
      } else {
        const frame = this.frame
        this.frame = this.header
        this.decode(frame)
      }
    }
  }

  decode(frame) {
    const kind = frame[0]
    if (kind === 0) {
      const bytes = frame.subarray(1)
      const text = b4a.toString(bytes)
      if (!b4a.equals(b4a.from(text), bytes)) throw new Error('Invalid UTF-8')
      let json
      try {
        json = JSON.parse(text)
      } catch {
        throw new Error('Invalid IPC JSON')
      }
      if (!json || typeof json !== 'object' || Array.isArray(json)) throw new Error('Invalid control')
      return this.receive(0, 0, json)
    }
    if (frame.length < 5 || (kind === 3 && frame.length !== 9)) throw new Error('Invalid IPC body')
    const data = kind === 3 ? b4a.readUInt32LE(frame, 5) : frame.subarray(5)
    if (!valid(kind, data)) throw new Error('Invalid IPC packet')
    this.receive(kind, b4a.readUInt32LE(frame, 1), data)
  }

  end() {
    if (this.frame !== this.header || this.offset) throw new Error('Truncated IPC frame')
  }
}

class Output {
  constructor(stream) {
    this.stream = stream
    this.queue = []
    this.size = 0
    this.writing = false
    this.busy = false
    this.ending = false
  }

  event(data) {
    this.send(0, 0, data)
  }

  send(kind, link, data) {
    if (this.ending || this.stream.destroyed || (this.busy && kind === 2)) return
    const buf = encode(kind, link, data)
    this.queue.push(buf)
    this.size += buf.length
    if (this.size > 8 * MAX_FRAME) return this.stream.destroy(new Error('IPC output stalled'))
    if (this.size >= WINDOW) this.busy = true
    if (!this.writing) this.flush()
  }

  flush() {
    this.writing = true
    const batch = this.queue.length === 1 ? this.queue[0] : b4a.concat(this.queue)
    this.queue = []
    this.size = 0
    // On the pipes Rust creates, bare-pipe loses a write made inside the previous
    // write's callback, so the next batch waits for a new turn of the loop.
    this.stream.write(batch, () => setImmediate(() => this.flushed()))
  }

  flushed() {
    this.writing = false
    if (this.stream.destroyed) return
    if (this.queue.length) this.flush()
    if (this.busy && this.size < WINDOW) {
      this.busy = false
      this.ondrain?.()
    }
    if (this.ending && !this.writing) this.stream.end()
  }

  end() {
    this.ending = true
    if (!this.writing && !this.stream.destroyed) this.stream.end()
  }
}

module.exports = { Decoder, Output, encode, valid, WINDOW, VOICE }
