const b4a = require('b4a')
const c = require('compact-encoding')
const crypto = require('hypercore-crypto')
const sodium = require('sodium-universal')
const { hex, bytes, name, key, signed, rank } = require('./rules')
const { hash, sign, read } = require('./rooms')

function topics(secret, enc) {
  const code = bytes(secret)
  return {
    inviteTopic: hash(code, 'sandio/invite-topic/v1'),
    psk: hash(code, 'sandio/invite-psk/v1'),
    memberTopic: enc ? hash(bytes(enc), 'sandio/member-topic/v1') : null
  }
}

// Either side may finish opening its encrypted store first. Announce readiness
// before Hypercore starts offering channels, including on a shared connection.
function replicate(base, conn, mux, writer) {
  if (writer) {
    const core = base.store.get({ key: bytes(writer) })
    conn.once('close', () => core.close().catch(() => {}))
    core.ready().then(() => {
      if (!core.closing) core.core.replicator.setAllowPush(true)
    }).catch(() => conn.destroy())
  }
  const spec = { protocol: 'sandio/replicate/1', id: base.discoveryKey }
  function start() {
    const channel = mux.createChannel({ ...spec, onopen() {
      mux.unpair(spec)
      if (!base.closing && !conn.destroying) base.replicate(conn)
    } })
    channel?.open()
  }
  mux.pair(spec, start)
  start()
}

function winner(local, remote) {
  if (!local.key) return remote.key ? remote : null
  if (!remote.key) return local
  if (local.key === remote.key) return null
  if (local.count > 1 && remote.count > 1) return 'conflict'
  if (local.count !== remote.count) return local.count > 1 ? local : remote
  return local.key < remote.key ? local : remote
}

function describe(room) {
  return { key: room.key, count: room.meta?.members.length || 0 }
}

function valid(info) {
  return info.key === null ? info.count === 0
    : key(info.key) && Number.isInteger(info.count) && info.count >= 1 && info.count <= 256
}

function listen(room, session) {
  const topic = room.topic
  const spec = { protocol: 'sandio/join/1', id: topic.inviteTopic }
  // Another room may already own the connection when the peer adds this one.
  function start() {
    if (room.closed || room.topic !== topic || session.conn.destroying ||
        room.meta?.members.some(m => m.key === session.peer)) return
    new Join(room, session)
  }
  session.mux.pair(spec, start)
  start()
}

class Join {
  constructor(room, { conn, mux, peer, open }) {
    this.room = room
    this.net = room.app.net
    this.conn = conn
    this.peer = peer
    this.open = open
    this.topic = room.topic
    const { psk, inviteTopic } = this.topic
    const role = initiator => initiator ? 'initiator' : 'responder'
    const proof = initiator => hash(psk, role(initiator), conn.handshakeHash)
    // Both sides commit to a nonce before either is revealed. Otherwise someone with the
    // code could sit in the middle and search for two handshakes with equal numbers.
    const commit = (nonce, initiator) => hash(nonce, 'sandio/check-commit/v1', role(initiator), conn.handshakeHash)
    const nonce = crypto.randomBytes(32)
    this.reveal = theirs => {
      if (!key(theirs) || !b4a.equals(commit(bytes(theirs), !conn.isInitiator), this.commitment)) return false
      const pair = conn.isInitiator ? [nonce, bytes(theirs)] : [bytes(theirs), nonce]
      this.check = hash(conn.handshakeHash, 'sandio/check/v1', ...pair).subarray(0, 6)
      return true
    }
    this.stage = 'proof'
    const channel = mux.createChannel({
      protocol: 'sandio/join/1', id: inviteTopic, handshake: c.raw,
      onopen: data => {
        if (data.length !== 64 ||
            !sodium.sodium_memcmp(data.subarray(0, 32), proof(!conn.isInitiator))) return this.close()
        this.commitment = b4a.from(data.subarray(32))
        this.local = describe(room)
        this.stage = 'hello'
        this.send({ t: 'hello', nonce: hex(nonce), ...this.local })
      },
      onclose: () => {
        if (room.joins.get(peer) === this) room.joins.delete(peer)
        const link = this.link()
        if (link) link.close()
        if (!room.closed && room.pending === this) {
          room.cancel?.()
          room.pending = null
          room.status()
        }
      },
      messages: [{ onmessage: data => this.receive(data) }]
    })
    if (!channel) return
    this.channel = channel
    room.joins.set(peer, this)
    channel.open(b4a.concat([proof(conn.isInitiator), commit(nonce, conn.isInitiator)]))
  }

  link() {
    const link = this.net.sessions.get(this.peer)?.link
    if (link?.session.conn === this.conn && !link.room.member && link.room.id === this.room.id) return link
  }

  current() {
    const r = this.room
    return !r.closed && !this.channel.closed && !this.conn.destroying &&
      this.topic === r.topic && r.joins.get(this.peer) === this
  }

  close() {
    this.channel.close()
  }

  send(value) {
    this.channel.messages[0].send(b4a.from(JSON.stringify(value)))
  }

  async receive(data) {
    if (!this.current() || data.length > 1024) return this.close()
    try {
      const msg = JSON.parse(b4a.toString(data))
      if (msg?.t !== this.stage || typeof msg?.t !== 'string') return this.close()
      this.stage = null
      switch (msg.t) {
        case 'hello': return this.hello(msg)
        case 'offer': return this.offer()
        case 'writer': return await this.writer(msg)
        case 'ready': return this.approval()
        case 'approved':
          this.remoteApproved = true
          return await this.finish()
        case 'welcome':
          if (this.host || !this.approved || this.remote.key !== msg.key || !key(msg.enc) ||
              !name(msg.name) || this.room.pending !== this) return this.close()
          return await this.room.accept(this, msg)
        default: this.close()
      }
    } catch {
      this.close()
    }
  }

  hello(remote) {
    if (!valid(remote) || !this.reveal(remote.nonce)) return this.close()
    const selected = winner(this.local, remote)
    if (!selected) return this.close()
    const r = this.room
    if (selected === 'conflict') {
      // Only the peer's word: anyone with the code can say this. Warn, change nothing.
      r.conflict = true
      r.status()
      return this.close()
    }
    this.remote = remote
    this.host = selected === this.local
    if (!this.host) {
      this.stage = 'offer'
      return
    }
    if (rank(r.me?.role) < 1 || r.meta.members.length >= 256 || r.banned.has(this.peer)) {
      this.send({ t: 'cannot-admit' })
      return this.close()
    }
    this.stage = 'writer'
    this.send({ t: 'offer' })
  }

  offer() {
    if (this.room.pending || this.room.loading) return this.close()
    this.stage = 'ready'
    this.send({ t: 'writer', name: this.room.app.name, ...sign(this.net, this.remote.key) })
  }

  async writer({ name: display, writer, sig }) {
    const r = this.room
    if (rank(r.me?.role) < 1 || !name(display) || !signed(r.key, this.peer, writer, sig) ||
        await read(r.base.view, 'ban!' + this.peer) || !this.current()) return this.close()
    this.op = { t: 'member.add', key: this.peer, name: display, writer, sig }
    this.send({ t: 'ready' })
    this.approval()
  }

  approval() {
    const r = this.room
    if (!this.host) {
      if (r.pending || r.loading) return this.close()
      r.pending = this
      r.status('pending')
    }
    this.stage = this.host ? 'approved' : 'welcome'
    this.activate()
  }

  activate() {
    if (!this.approved && this.current() && (this.op || this.stage === 'welcome') &&
        !this.link()) this.open(this.check)
  }

  async approve(link) {
    if (!this.current() || this.approved || !link || this.link() !== link) {
      throw new Error('Approval expired')
    }
    this.approved = true
    if (!this.host) return this.send({ t: 'approved' })
    await this.finish()
  }

  async finish() {
    if (!this.approved || !this.remoteApproved || !this.current()) return
    const r = this.room
    if (!this.op || rank(r.me?.role) < 1 || r.key !== this.local.key) return this.close()
    await r.write(this.op)
    const member = r.meta?.members.find(m => m.key === this.peer)
    if (!this.current() || member?.writer !== this.op.writer) return this.close()
    this.send({ t: 'welcome', key: r.key, enc: r.enc, name: r.meta.name })
  }
}

module.exports = { listen, topics, replicate }
