const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const c = require('compact-encoding')
const { WINDOW, VOICE, valid } = require('./ipc')

const protocol = 'sandio/live/1'
// Long lines carry more than one window at a time. Peers that know this message may use more.
const EXTRA = 3 * WINDOW

class PacketQueue {
  constructor() {
    this.packets = []
    this.head = 0
  }

  push(packet) {
    this.packets.push(packet)
  }

  get first() {
    return this.packets[this.head]
  }

  take() {
    const data = this.first
    this.packets[this.head++] = null
    if (this.head === this.packets.length) {
      this.packets.length = this.head = 0
    } else if (this.head * 2 >= this.packets.length) {
      this.packets = this.packets.slice(this.head)
      this.head = 0
    }
    return data
  }
}

class Links {
  constructor(io) {
    this.io = io
    this.next = 1
    this.open = new Map()
    io.ondrain = () => {
      for (const link of this.open.values()) link.pump()
    }
  }

  // refuse(topic) hears about live links to rooms this peer is not a member of.
  attach(session, current, refuse) {
    session.mux.pair({ protocol }, id => {
      const room = current()
      if (room && id && b4a.equals(room.topic, id)) this.start(session, room)
      else if (id) refuse(id)
    })
    session.conn.on('message', data => session.link?.voice(data))
  }

  start(session, room) {
    if (!session.link && !session.conn.destroying) new Link(this, session, room)
  }

  receive(kind, id, data) {
    const link = this.open.get(id)
    if (!link) return // Rust may still be draining a previous link.
    if (!valid(kind, data)) return link.close()
    link.input(kind, data)
  }

  close(id) {
    this.open.get(id)?.close()
  }
}

class Link {
  constructor(links, session, room) {
    this.links = links
    this.io = links.io
    this.session = session
    this.room = room
    this.id = 0
    this.tag = crypto.randomBytes(8)
    this.seq = 0

    // Each receiver grants its own window. Don't pause a shared replication stream.
    this.local = WINDOW
    this.remote = WINDOW
    this.limit = WINDOW
    this.incoming = WINDOW + EXTRA
    this.consumed = 0
    this.written = 0
    this.queue = new PacketQueue()
    this.inbox = new PacketQueue()
    this.delivered = 0
    const channel = session.mux.createChannel({
      protocol: room.member ? protocol : 'sandio/approval/1',
      id: room.topic,
      handshake: c.raw,
      onopen: tag => this.open(tag),
      onclose: () => this.closed(),
      ondrain: () => this.pump(),
      messages: [
        { onmessage: data => this.packet(data) },
        { onmessage: data => this.credit(data) },
        { onmessage: data => this.voice(data, true) },
        { onmessage: data => this.extend(data) }
      ]
    })
    if (!channel) return
    session.link = this
    this.channel = channel
    channel.open(this.tag)
  }

  open(tag) {
    const { conn, route, peer } = this.session
    if (tag.length !== 8 || !this.room.allowed()) return this.reject()
    if (!this.room.member) this.session.mux.unpair(this.channel)
    this.remoteTag = b4a.from(tag)
    this.id = this.links.next++
    this.links.open.set(this.id, this)
    const more = b4a.allocUnsafe(4)
    b4a.writeUInt32LE(more, EXTRA, 0)
    this.channel.messages[3].send(more)
    this.room.welcome?.()
    this.io.event({
      e: 'link.open', link: this.id, room: this.room.id, peer,
      member: this.room.member, check: b4a.toString(this.room.check || conn.handshakeHash.subarray(0, 6), 'hex'),
      hash: b4a.toString(conn.handshakeHash, 'hex'),
      route, initiator: conn.isInitiator
    })
  }

  close() {
    this.channel.close()
  }

  closed() {
    if (this.session.link === this) this.session.link = null
    if (this.links.open.delete(this.id)) this.io.event({ e: 'link.close', link: this.id })
    this.id = 0
  }

  reject() {
    this.session.mux.destroy()
  }

  packet(data) {
    if (!this.id || !valid(1, data) || data.length > this.incoming) return this.reject()
    this.incoming -= data.length
    if (this.io.busy || this.inbox.first) this.inbox.push(b4a.from(data))
    else this.deliver(data)
  }

  deliver(data) {
    this.delivered += data.length
    this.io.send(1, this.id, data)
  }

  credit(data) {
    if (data.length !== 4) return this.reject()
    const bytes = b4a.readUInt32LE(data, 0)
    if (!bytes || this.remote + bytes > this.limit) return this.reject()
    this.remote += bytes
    this.pump()
  }

  extend(data) {
    const bytes = data.length === 4 ? b4a.readUInt32LE(data, 0) : 0
    if (!bytes || bytes > 16 * WINDOW || this.limit !== WINDOW) return this.reject()
    this.limit += bytes
    this.remote += bytes
    this.pump()
  }

  input(kind, data) {
    if (kind === 2) return this.sendVoice(data)
    if (kind === 3) {
      if (data > this.delivered) return this.close()
      this.delivered -= data
      this.consumed += data
    } else {
      if (data.length > this.local) return this.close()
      this.local -= data.length
      this.queue.push(data)
    }
    this.pump()
  }

  pump() {
    if (!this.id || this.session.conn.destroying) return
    while (this.inbox.first && !this.io.busy) this.deliver(this.inbox.take())
    if (!this.channel.drained || this.io.busy) return
    const [packet, credit] = this.channel.messages
    if (this.written) {
      const bytes = this.written
      this.local += bytes
      this.written = 0
      this.io.send(3, this.id, bytes)
    }
    if (this.consumed) {
      const buf = b4a.allocUnsafe(4)
      b4a.writeUInt32LE(buf, this.consumed, 0)
      this.incoming += this.consumed
      this.consumed = 0
      if (!credit.send(buf)) return
    }
    while (!this.io.busy && this.queue.first && this.queue.first.length <= this.remote) {
      const data = this.queue.take()
      this.remote -= data.length
      if (!packet.send(data)) {
        this.written = data.length
        break
      }
      this.local += data.length
      this.io.send(3, this.id, data.length)
    }
  }

  sendVoice(data) {
    if (!this.channel.drained || !this.room.member || this.session.conn.destroying) return
    const msg = b4a.allocUnsafe(10 + data.length)
    // Delayed datagrams must not cross a room switch on the same Noise session.
    msg.set(this.remoteTag)
    msg[8] = this.seq & 255
    msg[9] = this.seq >> 8
    this.seq = (this.seq + 1) & 65535
    msg.set(data, 10)
    if (this.session.route === 'lan') this.channel.messages[2].send(msg)
    else this.session.conn.trySend(msg)
  }

  voice(msg, ordered = false) {
    if (!this.id || !this.room.member || this.io.busy) return
    if (ordered !== (this.session.route === 'lan') || msg.length < 11 || msg.length > VOICE + 10) return
    if (msg[10] !== 1 || !b4a.equals(msg.subarray(0, 8), this.tag)) return
    const seq = msg[8] | (msg[9] << 8)
    if (this.last !== undefined) {
      const diff = (seq - this.last) & 65535
      if (!diff || diff >= 32768) return
    }
    this.last = seq
    this.io.send(2, this.id, msg.subarray(10))
  }
}

module.exports = Links
