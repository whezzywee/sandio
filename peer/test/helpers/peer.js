const crypto = require('hypercore-crypto')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const Engine = require('../../lib/engine')
const { hex, bytes } = require('../../lib/rules')
const { read } = require('../../lib/rooms')

const random = n => hex(crypto.randomBytes(n))
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))
const saved = () => ({ id: random(8), secret: random(10), name: 'Group' })

async function until(condition, label, ms = 7000) {
  const end = Date.now() + ms
  while (!await condition()) {
    if (Date.now() >= end) throw new Error('Timeout waiting for ' + label)
    await delay(15)
  }
}

class Peer {
  constructor(t, bootstrap, room, name) {
    this.events = []
    this.room = room
    this.seed = random(32)
    this.key = hex(crypto.keyPair(bytes(this.seed)).publicKey)
    this.home = fs.mkdtempSync('./test/c-')
    this.name = name
    this.bootstrap = bootstrap
    this.engine = new Engine({ event: e => this.events.push(e) })
    t.teardown(async () => {
      await this.engine.close()
      fs.rmSync(this.home, { recursive: true })
    }, { force: true })
  }

  async start(rooms = [], bootstrap = this.bootstrap, active = this.room.id) {
    await this.engine.command({ c: 'init', v: 1, home: this.home, name: this.name, lan: false,
      rooms, active, seed: this.seed, bootstrap })
    return this
  }

  get net() { return this.engine.net }
  get current() { return this.engine.community.rooms.get(this.room.id) }
  get base() { return this.current?.base }
  get me() { return this.current?.me }
  get saved() {
    const { key, enc, invite } = this.current
    return { ...this.room, key, enc, invite }
  }

  async restart(online = true, active = this.room.id, rooms = [this.saved]) {
    await this.engine.close()
    return this.start(rooms, online ? this.bootstrap : [], active)
  }

  send(c, args = {}) { return this.engine.command({ c, room: this.room.id, ...args }) }
  history(args) { return this.send('history', { channel: 'general', limit: 50, ...args }) }
  post(body, id = random(16), args) { return this.send('post', { channel: 'general', body, id, ...args }) }
  link(other) { return [...this.net.links.open.values()].find(l => l.session.peer === other.key) }
  has(id) { return this.base && read(this.base.view, 'id!' + id) }
  async create() {
    await this.start()
    await this.send('room.create', { room: this.room, name: this.room.name })
    await this.net.swarm.flush()
    return this
  }
}

async function approve(a, b) {
  await until(() => a.link(b) && b.link(a), 'approval links')
  await b.send('admit', { link: b.link(a).id })
  await a.send('admit', { link: a.link(b).id })
  await until(() => b.me && a.link(b)?.room.member && b.link(a)?.room.member, 'live member links')
}

async function join(a, b) {
  await b.start()
  await b.send('room.add', { room: b.room })
  await approve(a, b)
  return b
}

async function people(t, bootstrap, count = 2) {
  const room = saved()
  const peers = []
  for (let i = 0; i < count; i++) {
    const p = new Peer(t, bootstrap, room, 'User ' + i)
    peers.push(i ? await join(peers[0], p) : await p.create())
  }
  return peers
}

module.exports = { random, delay, saved, until, Peer, approve, join, people }
