const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const Engine = require('../lib/engine')
const b4a = require('b4a')
const c = require('compact-encoding')
const DHT = require('hyperdht')
const Protomux = require('protomux')
const { OplogMessage } = require('autobase/lib/messages')
const { hex, bytes, decide } = require('../lib/rules')
const { hash, sign, read } = require('../lib/rooms')
const { topics } = require('../lib/join')

const random = n => hex(crypto.randomBytes(n))
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))
const saved = () => ({ id: random(8), secret: random(10), name: 'Group' })

async function until(condition, label) {
  const end = Date.now() + 7000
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

async function role(a, b, role) {
  await a.send('role', { key: b.key, role })
  await until(() => b.me.role === role, role)
}

test('encrypted communities on one local DHT', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)

  await t.test('proof before approval, wrong code, ordinary members cannot admit', async t => {
    const room = saved()
    const a = await new Peer(t, bootstrap, room, 'A').create()
    const b = await new Peer(t, bootstrap, room, 'B').start()
    const wrong = await new Peer(t, bootstrap, { ...room, secret: random(10) }, 'Wrong').start()
    await wrong.send('room.add', { room: wrong.room })
    // Force discovery on the right topic with the wrong PSK.
    wrong.current.topic.inviteTopic = a.current.topic.inviteTopic
    wrong.net.swarm.joinPeer(bytes(a.key))
    await until(() => wrong.net.sessions.has(a.key), 'wrong code connection')
    await delay(100)
    t.absent(wrong.link(a) || a.link(wrong) || wrong.me)
    t.is(a.current.meta.members.length, 1)
    await b.send('room.add', { room })
    await until(() => a.link(b) && b.link(a), 'proof')
    const link = p => p.events.find(e => e.e === 'link.open')
    t.is(link(a).check, link(b).check)
    t.is(link(a).member, false)
    await a.send('admit', { link: a.link(b).id })
    t.absent(b.base)
    await b.send('admit', { link: b.link(a).id })
    await until(() => b.me && a.link(b)?.room.member, 'welcome')
    t.is(b.saved.enc, a.saved.enc)
    t.is(hex(b.base.encryptionKey), a.saved.enc)
    t.alike(b.current.meta.channels.map(ch => ch.id), ['general', 'voice'])
    await b.net.swarm.flush()
    await a.engine.close()
    const c = await new Peer(t, bootstrap, room, 'C').start()
    await c.send('room.add', { room })
    await until(() => c.net.sessions.has(b.key), 'ordinary member')
    await delay(100)
    t.absent(c.link(b) || b.link(c) || c.me)
    t.is(b.current.meta.members.length, 2)
  })

  await t.test('idempotency, media, paging, sparse tail diffs, restart with inactive rooms', async t => {
    const [a, b] = await people(t, bootstrap)
    const ids = [random(16), random(16), random(16)]
    const media = { id: '18446744073709551615', name: 'poster.jpg', size: 52, poster: '' }
    await a.post('one', ids[0])
    await a.post('two', ids[1], { media, reply: ids[0] })
    await a.post('three', ids[2])
    await until(() => b.has(ids[2]), 'all messages')
    await b.post('duplicate', ids[0])
    await b.base.append({ t: 'msg', channel: 'general', body: 'duplicate', id: ids[0], ts: 1 })
    t.alike((await b.history()).order, ids)
    const tail = await a.history({ limit: 2 })
    t.alike(tail.order, ids.slice(1))
    t.ok(tail.more)
    t.alike(tail.items[0].media, media)
    const first = await a.history({ before: ids[1] })
    t.is(first.items[0].body, 'one')
    t.absent(first.more)
    await a.send('edit', { id: ids[1], body: 'updated' })
    const last = a.events.filter(e => e.e === 'messages').pop()
    t.alike(last.order, ids)
    t.alike(last.items.map(m => m.id), [ids[1]])
    t.ok(last.items[0].edited)
    t.is(last.items[0].ts, tail.items[0].ts, 'an edit keeps the original time')
    await a.send('delete', { id: ids[1] })
    const deleted = (await a.history()).items[1]
    t.ok(deleted.deleted && !deleted.body && !deleted.media)
    await t.exception(a.send('edit', { id: ids[1], body: 'resurrect' }))
    await t.exception(a.post('🙂'.repeat(2049)))
    await t.exception(a.post('media', random(16), { media: { ...media, poster: 'A'.repeat(20001) } }))
    await t.exception(a.send('room.name', { name: 'x'.repeat(33) }))
    await until(async () => (await b.history()).items[1].deleted, 'delete replicated')
    const other = saved()
    await b.send('room.create', { room: other, name: 'Second' })
    const second = b.engine.community.rooms.get(other.id)
    const rooms = [b.saved, { ...other, key: second.key, enc: second.enc }]
    await b.restart(true, other.id, rooms)
    t.is(b.engine.community.rooms.size, 2)
    t.alike((await b.history()).order, ids)
    const next = random(16)
    await a.post('background', next)
    await until(() => b.has(next), 'background replication')
    t.absent(a.link(b))
    await b.send('room.active')
    await until(() => a.link(b), 'reactivation')
    t.ok(b.events.some(e => e.e === 'messages' && e.order.includes(next)))
  })

  await t.test('writer identity, forged operations, roles, channels, moderation and invite reset', async t => {
    const [a, b, c] = await people(t, bootstrap, 3)
    const id = random(16)
    const post = random(16)
    await a.post('protected', id)
    await a.send('channel.add', { id: 'news', kind: 'text', name: 'News', locked: false })
    await a.send('channel.edit', { id: 'news', name: 'Updates', locked: true })
    await until(() => b.current.meta.channels.some(ch => ch.locked), 'locked channel')
    const d = new Peer(t, bootstrap, a.room, 'D')
    await d.start()
    const add = { t: 'member.add', key: d.key, name: 'D', ...sign(d.net, a.saved.key) }
    const invalid = [
      { t: 'init', owner: b.key, name: 'Hijack', ownerName: 'x', ...sign(b.net, a.saved.key) },
      add, { t: 'member.role', key: b.key, role: 'admin' }, { t: 'member.remove', key: c.key, ban: true },
      { t: 'member.unban', key: c.key }, { t: 'room.name', name: 'forged' },
      { t: 'room.invite', invite: random(10) }, { t: 'channel.remove', id: 'news' },
      { t: 'channel.add', id: 'x', name: 'X', kind: 'text', locked: false },
      { t: 'channel.edit', id: 'news', name: 'X', locked: false },
      { t: 'msg', id: post, channel: 'news', body: 'forged', ts: 1 },
      { t: 'msg', id: post, channel: 'general', body: 'forged', ts: 1, author: a.key },
      { t: 'msg.edit', id, body: 'forged', ts: 1 }, { t: 'msg.delete', id },
      { t: 'member.name', name: ['invalid'] }, { t: 'msg', id: {}, body: {}, ts: 2 }, false, 'junk'
    ]
    await b.base.append(invalid)
    await b.send('name', { name: 'Bob' })
    await until(() => a.current.meta.members.some(m => m.name === 'Bob'), 'forged batch processed')
    t.is(a.current.meta.name, 'Group')
    t.is(a.current.meta.members.length, 3)
    t.is(a.current.meta.channels.length, 3)
    t.ok(a.current.meta.channels.find(ch => ch.id === 'news').locked)
    t.is(a.current.invite, null)
    t.is((await a.history()).items[0].body, 'protected')
    t.absent(await a.has(post))
    t.is(b.me.role, 'member')
    await t.exception(b.post('no', random(16), { channel: 'news' }))
    await t.exception(b.post('no', random(16), { channel: 'voice' }))
    await t.exception(a.send('room.leave'))
    await t.exception(a.send('role', { key: a.key, role: 'owner' }))
    await t.exception(a.current.write({ ...add, sig: '0'.repeat(128) }))
    await t.exception(a.current.write({ ...add, ...sign(d.net, a.saved.key, a.me.writer) }))
    await t.exception(a.current.write({ ...add, ...sign(d.net, random(32)) }))
    await role(a, b, 'admin')
    await until(() => b.base.isIndexer, 'admin indexer')
    await t.exception(b.send('role', { key: c.key, role: 'admin' }))
    await t.exception(b.send('role', { key: a.key, role: 'member' }))
    await b.send('room.name', { name: 'Renamed' })
    await b.send('channel.remove', { id: 'news' })
    await t.exception(b.send('channel.remove', { id: 'general' }))
    await b.send('channel.edit', { id: 'general', name: 'General', locked: true })
    await role(b, c, 'moderator')
    await c.post('allowed', post)
    await t.exception(c.send('delete', { id }))
    await t.exception(c.send('remove', { key: b.key, ban: true }))
    await t.exception(c.send('role', { key: b.key, role: 'member' }))
    await until(() => b.has(post), 'moderated message')
    await b.send('delete', { id: post })
    await b.send('invite.reset')
    await until(() => a.current.invite && a.current.invite === c.current.invite, 'reset')
    t.absent(hex(topics(a.room.secret).inviteTopic) === hex(a.current.topic.inviteTopic))
    const old = await new Peer(t, bootstrap, a.room, 'Old code').start()
    await old.send('room.add', { room: a.room })
    old.net.swarm.joinPeer(bytes(a.key))
    await until(() => old.net.sessions.has(a.key), 'old invite on direct connection')
    await delay(100)
    t.absent(old.link(a) || a.link(old) || old.me)
    await d.send('room.add', { room: { ...a.room, secret: a.current.invite } })
    await until(() => d.current.pending, 'new code')
    const host = [a, b, c].find(p => p.key === d.current.pending.peer)
    await approve(host, d)
    await until(() => c.link(d)?.room.member && a.link(d)?.room.member, 'replication to all')
    const revoked = c.link(d).session.conn
    await c.send('remove', { key: d.key, ban: true })
    t.ok(revoked.destroying || revoked.destroyed)
    await until(() => a.current.banned.has(d.key) && !a.link(d), 'ban and disconnect')
    await t.exception(a.current.write(add))
    await d.engine.close()
    await c.send('unban', { key: d.key })
    await until(() => !a.current.banned.has(d.key), 'unban')
    await c.current.write(add)
    await until(() => a.current.meta.members.some(m => m.key === d.key), 'moderator add')
    await c.send('remove', { key: d.key, ban: false })
    await role(b, c, 'member')
    await role(a, b, 'moderator')
    await until(() => c.current.meta.members.find(m => m.key === b.key)?.role === 'moderator', 'demotion')
    await c.send('room.leave')
    await until(() => !a.current.meta.members.some(m => m.key === c.key), 'voluntary leave')
    t.absent(c.current)
  })

  await t.test('offline author reaches a disconnected owner via a third writer and concurrent edits converge', async t => {
    const [a, b, c] = await people(t, bootstrap, 3)
    const x = random(16)
    const y = random(16)
    const z = random(16)
    const race = random(16)
    await a.post('original A', x)
    await c.post('original C', y)
    await c.post('concurrent edit and delete', race)
    for (const p of [a, b, c]) {
      await until(async () => await p.has(x) && await p.has(y) && await p.has(race), 'shared history')
    }
    await a.restart(false)
    await c.restart(false)
    await a.send('edit', { id: x, body: 'edited A' })
    await c.send('edit', { id: y, body: 'edited C' })
    await a.send('delete', { id: race })
    await c.send('edit', { id: race, body: 'racing edit' })
    await c.post('sent while offline', z)
    t.absent(await a.has(z))
    await c.restart()
    await until(() => b.has(z), 'author to intermediate')
    const savedC = c.saved
    await c.engine.close()
    await a.restart()
    await until(() => a.has(z), 'intermediate to owner without the author')
    t.is((await a.history()).items.find(m => m.id === z).author, c.key)
    await c.start([savedC])
    await until(async () => {
      const pages = await Promise.all([a.history(), b.history(), c.history()])
      return pages.every(page => page.items.filter(m => m.edited && !m.deleted).length === 2 &&
        page.items.find(m => m.id === race).deleted &&
        JSON.stringify(page) === JSON.stringify(pages[0]))
    }, 'identical offline edits and linearization')
    t.alike(await b.history(), await a.history())
    t.alike(await c.history(), await a.history())
  })

  await t.test('legacy upgrade, singleton tie-break and adoption of a larger room', async t => {
    const room = { ...saved(), secret: [...crypto.randomBytes(10)] }
    const peers = ['A', 'B', 'C', 'D'].map(name => new Peer(t, bootstrap, room, name))
    const [a, b, c, d] = peers
    for (const p of [a, b, c]) {
      await p.start([room], [])
      t.ok(p.events.some(e => e.state === 'legacy'))
      await p.send('room.upgrade', { name: 'Upgraded' })
      t.is(p.me.role, 'owner')
    }
    const winner = [a.saved.key, b.saved.key].sort()[0]
    for (const p of [a, b, c]) {
      await p.restart(true, room.id, [p.saved])
      await p.net.swarm.flush()
      if (p === b) {
        const host = a.saved.key === winner ? a : b
        await approve(host, host === a ? b : a)
        t.is(a.saved.key, winner)
        t.is(b.saved.key, winner)
      }
      if (p === c) {
        await until(() => c.current.pending, 'singleton adoption')
        await approve(c.current.pending.peer === a.key ? a : b, c)
        t.is(c.saved.key, winner)
      }
    }
    await d.start([room])
    await until(() => d.current.pending, 'legacy join')
    await approve(peers.find(p => p.key === d.current.pending.peer), d)
    t.is(d.saved.key, winner)
  })

  await t.test('two communities with multiple members report conflict and keep their own keys', async t => {
    const room = saved()
    const a = await new Peer(t, bootstrap, room, 'A').create()
    const b = await join(a, new Peer(t, bootstrap, room, 'B'))
    const first = a.saved
    await a.engine.close()
    await b.engine.close()
    const c = await new Peer(t, bootstrap, room, 'C').create()
    await join(c, new Peer(t, bootstrap, room, 'D'))
    const second = c.saved
    await a.start([first])
    await until(() => a.events.some(e => e.conflict && e.state === 'open'), 'split community warning')
    t.is(a.saved.key, first.key)
    t.is(c.saved.key, second.key)
    t.absent(a.link(c))
  })

  await t.test('upgrade while two legacy PCs are already connected', async t => {
    const room = saved()
    const a = new Peer(t, bootstrap, room, 'A')
    const b = new Peer(t, bootstrap, room, 'B')
    await a.start([room])
    await a.net.swarm.flush()
    await b.start([room])
    await until(() => a.net.sessions.has(b.key) && !a.current.joins.size, 'both legacy')
    await a.send('room.upgrade', { name: 'Upgraded' })
    await approve(a, b)
    t.is(a.saved.key, b.saved.key)
    const [x, y] = [a, b].map(p => p.events.find(e => e.e === 'link.open' && !e.member))
    t.is(x.hash, y.hash)
    t.is(x.check, y.check)
    t.not(x.check, x.hash.slice(0, 12), 'numbers are not the handshake hash')
    t.is(x.initiator, !y.initiator)
  })

  await t.test('a damaged room is reported and the others still open', async t => {
    const a = await new Peer(t, bootstrap, saved(), 'A').create()
    const id = random(16)
    await a.post('kept', id)
    const bad = { ...saved(), key: random(32), enc: 'not a key' }
    const waiting = { ...saved(), joining: true }
    a.events.length = 0
    await a.restart(false, a.room.id, [bad, a.saved, waiting])
    const state = room => a.events.findLast(e => e.e === 'room' && e.room === room.id).state
    t.is(state(bad), 'failed')
    t.is(state(a.room), 'open')
    t.is(state(waiting), 'joining')
    t.ok(await a.has(id))
  })

  await t.test('a second room shares a connection while each log stays isolated', async t => {
    const [a, b] = await people(t, bootstrap)
    const second = saved()
    const conn = a.link(b).session.conn
    await a.send('room.create', { room: second, name: 'Second' })
    await a.send('room.active', { room: second.id })
    await b.send('room.add', { room: second })
    await b.send('room.active', { room: second.id })
    await until(() => a.link(b) && b.link(a) && !b.link(a).room.member, 'second approval')
    await approve(a, b)
    const x = random(16)
    const y = random(16)
    await a.post('one', x)
    await a.post('two', y, { room: second.id })
    const other = b.engine.community.rooms.get(second.id)
    await until(async () => await b.has(x) && await read(other.base.view, 'id!' + y), 'both logs')
    t.is(a.link(b).session.conn, conn)
    t.absent(await b.has(y))
    t.absent(await read(other.base.view, 'id!' + x))
  })

  await t.test('member and channel caps, zero-length indexer demotion and removal', async t => {
    const a = await new Peer(t, bootstrap, saved(), 'A').create()
    const b = await new Peer(t, bootstrap, a.room, 'B').start()
    const add = { t: 'member.add', key: b.key, name: 'B', ...sign(b.net, a.saved.key) }
    const state = { writer: a.me.writer, context: a.saved.key, meta: a.current.meta }
    t.absent(decide(add, { ...state, meta: { ...state.meta, members: Array(256).fill(a.me) } }))
    t.absent(decide({ t: 'channel.add', id: 'extra', name: 'extra', kind: 'voice', locked: false },
      { ...state, meta: { ...state.meta, channels: Array(50).fill({}) } }))
    await a.current.write(add)
    await a.send('role', { key: b.key, role: 'admin' })
    await a.send('role', { key: b.key, role: 'member' })
    t.is(a.base.system.pendingIndexers.length, 0)
    await a.send('remove', { key: b.key, ban: false })
    t.is(a.current.meta.members.length, 1)
    t.absent(a.current.banned.has(b.key))
  })

  await t.test('ownership moves in one step, then the old owner may leave', async t => {
    const [a, b, c] = await people(t, bootstrap, 3)
    await b.base.append({ t: 'member.role', key: b.key, role: 'owner' })
    await a.send('role', { key: b.key, role: 'admin' })
    await until(() => b.me.role === 'admin' && c.current.meta.members.some(m => m.role === 'admin'), 'admin')
    await t.exception(b.send('role', { key: b.key, role: 'owner' }))
    await t.exception(b.send('role', { key: c.key, role: 'owner' }))
    await a.send('role', { key: c.key, role: 'owner' })
    await until(() => c.me.role === 'owner', 'new owner')
    for (const p of [a, b, c]) {
      await until(() => p.current.meta.members.filter(m => m.role === 'owner').length === 1 &&
        p.current.meta.members.find(m => m.key === a.key).role === 'admin', 'one owner everywhere')
    }
    await until(() => c.base.isIndexer, 'owner indexes')
    await t.exception(a.send('role', { key: c.key, role: 'member' }))
    await a.send('room.leave')
    await until(() => c.current.meta.members.length === 2, 'old owner left')
    await c.send('room.name', { name: 'Mine' })
    await until(() => b.current.meta.name === 'Mine', 'new owner acts')
    const alone = await new Peer(t, bootstrap, saved(), 'Alone').create()
    await alone.send('room.leave')
    t.absent(alone.current)
  })

  await t.test('approval numbers need the nonce that was committed to', async t => {
    const a = await new Peer(t, bootstrap, saved(), 'A').create()
    const { inviteTopic, psk } = topics(a.room.secret)
    for (const honest of [false, true]) {
      const dht = new DHT({ bootstrap })
      const conn = dht.connect(bytes(a.key))
      conn.on('error', () => {})
      await new Promise(resolve => conn.once('open', resolve))
      const role = conn.isInitiator ? 'initiator' : 'responder'
      const nonce = crypto.randomBytes(32)
      const commit = hash(nonce, 'sandio/check-commit/v1', role, conn.handshakeHash)
      let closed = false
      const key = hex(crypto.randomBytes(32))
      const mux = new Protomux(conn)
      mux.pair({ protocol: 'sandio/approval/1', id: inviteTopic }, () => {
        mux.createChannel({ protocol: 'sandio/approval/1', id: inviteTopic, handshake: c.raw }).open(crypto.randomBytes(8))
      })
      const ch = mux.createChannel({ protocol: 'sandio/join/1', id: inviteTopic, handshake: c.raw,
        onclose: () => { closed = true },
        messages: [{ encoding: c.raw, onmessage: data => {
          const { t: step, nonce: theirs, key: room } = JSON.parse(b4a.toString(data))
          const send = v => ch.messages[0].send(b4a.from(JSON.stringify(v)))
          if (step === 'hello') {
            ch.room = room
            ch.theirs = theirs
            send({ t: 'hello', nonce: honest ? hex(nonce) : random(32), key: null, count: 0 })
          } else if (step === 'offer') {
            const id = { net: { keyPair: dht.defaultKeyPair } }
            send({ t: 'writer', name: 'Raw', ...sign(id.net, ch.room, key) })
          }
        } }] })
      ch.open(b4a.concat([hash(psk, role, conn.handshakeHash), commit]))
      const opened = () => a.events.find(e => e.e === 'link.open')
      await until(() => honest ? opened() : closed, 'nonce check')
      if (honest) {
        const pair = conn.isInitiator ? [nonce, bytes(ch.theirs)] : [bytes(ch.theirs), nonce]
        t.is(opened().check, hex(hash(conn.handshakeHash, 'sandio/check/v1', ...pair).subarray(0, 6)))
      } else t.absent(opened(), 'a different nonce never reaches approval')
      conn.destroy()
      await dht.destroy({ force: true })
    }
  })

  await t.test('entries Autobase refuses only silence the member who wrote them', async t => {
    const attacks = {
      json: n => [{ ...n, node: { ...n.node, value: b4a.from('{bad') } }],
      'repeated heads': (n, own) => [n, { ...n, node: { ...n.node, heads: [own, own] } }]
    }
    for (const [label, make] of Object.entries(attacks)) {
      const [a, b] = await people(t, bootstrap)
      await b.post('fine')
      await until(async () => (await a.history()).items.length === 1, 'first message')
      const { local } = b.base
      b.base.localWriter.frozen = true // The attacker's own copy must not read it.
      const raw = local.session({ valueEncoding: 'binary' })
      await raw.ready()
      const last = await local.get(local.length - 1)
      const length = local.length + 1
      const blocks = make(last, { key: local.key, length })
      await raw.append(blocks.map(block => c.encode(OplogMessage, block)))
      await until(() => a.base.activeWriters.get(local.key)?.frozen, label)
      const id = random(16)
      await a.post('after', id)
      t.ok(await a.has(id), label + ': room still works')
      await a.restart()
      await a.send('remove', { key: b.key, ban: true })
      t.is(a.current.meta.members.length, 1, label + ': the member can be banned after a restart')
    }
  })

  await t.test('a stranger with the code cannot crash, enter or stall a room', async t => {
    const [a, b] = await people(t, bootstrap)
    await a.post('before', random(16))
    const enc = crypto.randomBytes(32)
    const { inviteTopic, psk } = topics(a.room.secret, hex(enc))
    const junk = () => {
      const k = Math.floor(Math.random() * 6)
      if (k === 0) return b4a.alloc(0)
      if (k === 1) return crypto.randomBytes(1 + Math.floor(Math.random() * 2000))
      if (k === 2) return b4a.alloc(70000, 1)
      if (k === 3) return b4a.from('{"t":"' + ['hello', 'offer', 'writer', 'ready', 'approved', 'welcome'][k + 1] + '"}')
      if (k === 4) return b4a.from('[null]')
      return b4a.from(JSON.stringify({ t: 'hello', key: null, count: 0, __proto__: null, constructor: 1 }))
    }
    let reached = 0
    for (let round = 0; round < 24; round++) {
      const dht = new DHT({ bootstrap })
      const conn = dht.connect(bytes(a.key))
      conn.on('error', () => {})
      const opened = await Promise.race([new Promise(resolve => conn.once('open', () => resolve(true))), delay(3000)])
      if (opened) {
        const mux = new Protomux(conn)
        const proof = b4a.concat([hash(psk, conn.isInitiator ? 'initiator' : 'responder', conn.handshakeHash), crypto.randomBytes(32)])
        const specs = [
          ['sandio/join/1', inviteTopic, round % 3 ? proof : junk(), 1], ['sandio/live/1', inviteTopic, junk(), 3],
          ['sandio/approval/1', inviteTopic, crypto.randomBytes(8), 3], ['sandio/replicate/1', a.base.discoveryKey, null, 1],
          ['hypercore/alpha', a.base.discoveryKey, null, 1], ['sandio/live/1', a.current.topic.memberTopic, crypto.randomBytes(8), 3]
        ]
        for (const [protocol, id, handshake, n] of specs) {
          const ch = mux.createChannel({ protocol, id, handshake: handshake && c.raw, unique: false,
            messages: Array.from({ length: n }, () => ({ encoding: c.raw,
              onmessage: data => { if (protocol === 'sandio/join/1' && data.length) reached++ } })) })
          if (!ch) continue
          ch.open(handshake)
          for (let i = 0; i < 8; i++) ch.messages[i % n].send(junk())
        }
        conn.trySend(junk())
        // Below Protomux: bytes that are not even valid frames.
        for (let i = 0; i < 4; i++) conn.write(crypto.randomBytes(40))
        await delay(40)
      }
      conn.destroy()
      await dht.destroy({ force: true })
    }
    const id = random(16)
    await a.post('after', id)
    await until(() => b.has(id), 'room still works')
    t.ok(reached >= 8, 'valid proofs got past the first gate')
    t.is(a.current.meta.members.length, 2)
    t.ok(a.link(b)?.room.member)
    await until(() => a.net.sessions.size === 1 && a.current.joins.size === 0, 'stranger sessions released')
  })
})
