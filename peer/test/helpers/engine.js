const assert = process.getBuiltinModule('assert/strict')
const fs = process.getBuiltinModule('fs')
const { join } = process.getBuiltinModule('path')
const { spawn } = process.getBuiltinModule('child_process')
const { randomBytes, createHash } = process.getBuiltinModule('crypto')
const crypto = require('hypercore-crypto')
const testnet = require('hyperdht/testnet')
const { Decoder, encode } = require('../../lib/ipc')

const random = size => randomBytes(size).toString('hex')
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

async function until(label, check, ms = 20000) {
  const end = Date.now() + ms
  for (;;) {
    const result = check()
    if (result) return result
    if (Date.now() >= end) throw new Error('Timeout waiting for ' + label)
    await delay(5)
  }
}

class Peer {
  constructor(t, bootstrap, room, name) {
    this.bootstrap = bootstrap
    this.room = room
    this.name = name
    this.seed = randomBytes(32)
    this.key = Buffer.from(crypto.keyPair(this.seed).publicKey).toString('hex')
    this.home = fs.mkdtempSync(join(__dirname, 'home-'))
    t.teardown(async () => {
      if (!this.closed && this.child) await this.stop(true)
      fs.rmSync(this.home, { recursive: true, force: true, maxRetries: 5 })
    }, { force: true })
  }

  async start(bootstrap = this.bootstrap, states = ['open']) {
    const rooms = this.saved ? [this.saved] : []
    this.closed = this.error = this.status = this.ready = this.network = null
    this.links = new Map()
    this.opened = []
    this.replies = new Map()
    this.messages = []
    this.n = 0
    const child = this.child = spawn(require('bare-runtime')(), [join(__dirname, '../../index.js')], {
      stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true
    })
    const decoder = new Decoder((kind, link, data) => {
      if (!kind) return this.event(data)
      assert.ok(this.links.has(link), 'packet for closed link')
      this.packet(kind, link, data)
    })
    const fail = err => { this.error ||= err }
    for (const stream of [child, child.stdin, child.stdout]) stream.on('error', fail)
    child.stdout.on('data', chunk => {
      try { decoder.push(chunk) } catch (err) { fail(err) }
    })
    child.once('close', (code, signal) => { this.closed = { code, signal } })
    await this.send('init', { v: 1, seed: this.seed.toString('hex'), home: this.home,
      name: this.name, port: 0, lan: false, bootstrap, rooms, active: this.room.id })
    assert.equal(this.ready, this.key)
    if (rooms.length) assert.ok(states.includes(this.status?.state), 'saved membership state')
    this.decoder = decoder
  }

  event(e) {
    switch (e.e) {
      case 'ready': this.ready = e.key; break
      case 'net': this.network = e; break
      case 'reply':
        assert.ok(e.n > 0 && e.n <= this.n && !this.replies.has(e.n))
        this.replies.set(e.n, e)
        break
      case 'room':
        assert.equal(e.room, this.room.id)
        assert.notEqual(e.state, 'failed')
        this.status = e
        if (e.state === 'open') {
          const { key, enc, invite, name } = e
          this.saved = { ...this.room, key, enc, invite, name }
        }
        break
      case 'messages': this.messages.push(e); break
      case 'link.open':
        assert.equal(e.room, this.room.id)
        assert.equal(e.route, 'direct')
        this.opened.push(e)
        this.links.set(e.link, e)
        break
      case 'link.close': assert.ok(this.links.delete(e.link)); break
    }
  }

  wait(label, check, ms) {
    return until(this.name + ' ' + label, () => {
      if (this.error) throw this.error
      if (this.closed && label !== 'quit') throw new Error(this.name + ' exited unexpectedly')
      return check()
    }, ms)
  }

  write(kind, link, data) {
    this.child.stdin.write(encode(kind, link, data))
  }

  async send(c, args = {}) {
    const n = ++this.n
    this.write(0, 0, { c, n, room: this.room.id, ...args })
    const reply = await this.wait(c, () => this.replies.get(n))
    if (!reply.ok) throw new Error(c + ': ' + reply.error)
    return reply
  }

  async stop(kill = false) {
    if (kill) assert.ok(this.child.kill('SIGKILL'), 'engine terminated')
    else await this.send('quit')
    await until(this.name + ' exit', () => this.closed, 5000)
    if (!kill) {
      assert.equal(this.closed.code, 0)
      this.decoder.end()
    }
  }

  link(peer, member = true) {
    return [...this.links.values()].find(e => e.peer === peer.key && e.member === member)
  }

  post(body, id = random(16), channel = 'general') {
    return this.send('post', { id, channel, body }).then(() => id)
  }

  history(channel = 'general') {
    return this.send('history', { channel, limit: 50 }).then(r => r.items)
  }

  message(id, check = () => true, channel = 'general') {
    return this.wait('message ' + id, () => {
      for (const e of this.messages) {
        if (e.channel !== channel) continue
        const found = e.items.find(m => m.id === id && check(m))
        if (found) return found
      }
    })
  }
}

async function connected(a, b, member = true) {
  const [x, y] = await Promise.all([a.wait('link', () => a.link(b, member)),
    b.wait('link', () => b.link(a, member))])
  assert.match(x.hash, /^(?:[a-f0-9]{64}){1,2}$/)
  assert.equal(x.hash, y.hash)
  if (!member) assert.notEqual(x.check, x.hash.slice(0, 12))
  assert.equal(x.check, y.check)
  assert.equal(x.initiator, !y.initiator)
  return [x.link, y.link]
}

async function group(t, count = 2) {
  const net = await testnet(3)
  t.teardown(() => net.destroy(), { force: true, order: Infinity })
  const secret = randomBytes(10)
  const id = createHash('blake2s256').update('sandio/beacon/v3').update(secret).digest('hex').slice(0, 16)
  const room = { id, secret: secret.toString('hex'), name: 'Friends' }
  const peers = []
  for (const name of ['Alice', 'Bob', 'Cara'].slice(0, count)) {
    const p = new Peer(t, net.bootstrap, room, name)
    await p.start()
    const owner = peers[0]
    if (!owner) {
      await p.send('room.create', { room, name: room.name })
      assert.equal(p.status.role, 'owner')
      assert.deepEqual(p.status.channels.map(ch => ch.id), ['general', 'voice'])
    } else {
      await p.send('room.add', { room: { ...room, joining: true } })
      const [host, guest] = await connected(owner, p, false)
      await owner.send('admit', { link: host })
      await assert.rejects(p.history(), /Unknown channel/)
      assert.equal(p.status.state, 'pending')
      assert.ok(!p.status.enc && !owner.link(p))
      await p.send('admit', { link: guest })
      await p.wait('membership', () => p.status.state === 'open')
      assert.equal(p.status.role, 'member')
      assert.ok(p.status.enc && p.status.enc === owner.status.enc)
      assert.equal(p.status.key, owner.status.key)
      for (const other of peers) await connected(other, p)
    }
    peers.push(p)
  }
  return peers
}

module.exports = { group, connected, random, delay }
