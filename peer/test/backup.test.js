const test = require('brittle')
const testnet = require('hyperdht/testnet')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const path = globalThis.Bare ? require('bare-path') : require('path')
const Engine = require('../lib/engine')
const { hex } = require('../lib/rules')
const { saved, delay, until, Peer, join } = require('./helpers/peer')

const password = 'correct horse battery'
const bodies = async (p, channel = 'general') => (await p.send('history', { channel, limit: 50 })).items.map(m => m.body).join()

// Another device that starts from the file, like an app does.
async function restore(t, old, file, room, online = true) {
  const p = new Peer(t, old.bootstrap, room, old.name)
  fs.rmSync(p.home, { recursive: true })
  const { state } = await p.engine.command({ c: 'backup.open', file, password, into: p.home })
  p.seed = state.seed
  p.key = old.key
  await p.start(state.rooms, online ? old.bootstrap : [])
  return p
}

async function backup(p, name, rooms = [p.saved]) {
  const file = path.join(p.home, name)
  await p.engine.command({ c: 'backup.create', file, password, state: { seed: p.seed, rooms, name: p.name }, extra: { profile: path.join(p.home, 'profile') } })
  return file
}

test('a restored account goes on in a new log, and the old copy stops', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  await owner.post('one')
  await friend.post('two')
  await until(async () => await bodies(owner) === 'one,two', 'first messages')
  fs.writeFileSync(path.join(owner.home, 'profile'), 'me')
  const file = await backup(owner, 'x.sandio')
  const raw = fs.readFileSync(file)
  for (const secret of [owner.seed, room.secret, owner.current.enc, 'Owner', 'one', 'corestore']) {
    t.absent(raw.includes(secret), 'nothing readable inside')
  }
  t.absent(fs.existsSync(path.join(owner.home, 'backup')), 'no open copy left')
  // Only this copy and the friend know this one.
  await owner.post('after')
  await until(async () => await bodies(friend) === 'one,two,after')

  const copy = await restore(t, owner, file, room, false)
  t.is(fs.readFileSync(path.join(copy.home, 'profile'), 'utf8'), 'me')
  t.is(await bodies(copy), 'one,two', 'chats are there without anyone online')
  await until(() => copy.current.writes === 'waiting', 'waiting')
  await t.exception(copy.post('too early'), /Wait until a friend/)
  await owner.engine.close()
  await copy.restart()
  await until(() => copy.me && copy.current.writes === null, 'the friend confirmed the new log')
  t.is(copy.me.role, 'owner')
  await copy.post('back')
  await until(async () => await bodies(friend) === 'one,two,after,back', 'the friend gets new messages')
  await until(async () => await bodies(copy) === 'one,two,after,back', 'what came after the backup returns')
  await copy.send('channel.add', { id: 'x1', name: 'New', kind: 'text', locked: false })
  await until(() => friend.current.meta.channels.length === 3, 'still the owner for the others')

  // The old copy comes back. It sees what happened and can't write any more.
  await owner.start([{ ...room, key: copy.current.key, enc: copy.current.enc }])
  await until(() => owner.current.writes === 'replaced', 'the old copy knows')
  await t.exception(owner.post('no'), /restored on another device/)
  t.is(friend.current.meta.members.length, 2)
  await owner.engine.close()

  // Closing the old copy took the address they share off the network.
  await copy.restart()
  // A new member still joins through the restored owner, and a second restore works too.
  const third = await join(copy, new Peer(t, bootstrap, room, 'Third'))
  await until(async () => await bodies(third) === 'one,two,after,back', 'history for a new member')
  const again = await backup(copy, 'y.sandio')
  await copy.engine.close()
  const last = await restore(t, copy, again, room)
  await until(() => last.me && last.current.writes === null, 'confirmed again')
  await last.post('third log')
  await until(async () => (await bodies(third)).endsWith('third log') && (await bodies(friend)).endsWith('third log'))
  await last.restart()
  await last.post('later')
  await until(async () => (await bodies(third)).endsWith('later'))
  await until(() => last.current.writes === null)
})

test('friends reach the restored copy while the old one still runs', { timeout: 100000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  const copy = await restore(t, owner, await backup(owner, 'x.sandio'), room)
  await until(() => copy.me && copy.current.writes === null, 'confirmed', 40000)
  await until(() => owner.current.writes === 'replaced', 'the old copy knows', 40000)
  for (const again of [friend, owner, friend]) {
    await again.restart()
    const text = 'hello ' + Math.random()
    await until(() => friend.me && copy.engine.net.sessions.has(friend.key), 'the friend is back', 30000)
    await friend.post(text)
    await until(async () => (await bodies(copy)).endsWith(text), 'the message arrives')
    t.absent(owner.engine.net.sessions.size, 'nobody ends up at the old copy')
  }
  t.is(owner.current.writes, 'replaced')
})

test('alone, wrong passwords and changed files', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const p = await new Peer(t, bootstrap, room, 'Solo').create()
  await p.post('note')
  const file = await backup(p, 'x.sandio')
  await p.engine.close()
  const engine = new Engine({ event() {} })
  const into = path.join(p.home, 'into')
  const open = (file, word = password) => engine.command({ c: 'backup.open', file, password: word, into })
  await t.exception(open(file, password + '!'), /Wrong password/)
  await t.exception(p.engine.command({ c: 'backup.create', file, password: 'short', state: {} }))
  const raw = fs.readFileSync(file)
  const bad = path.join(p.home, 'bad')
  const change = at => { const b = Buffer.from(raw); b[at] ^= 1; return b }
  for (const data of [raw.subarray(0, raw.length - 1), raw.subarray(0, raw.length >> 1), change(3), change(30), change(60),
    change(raw.length >> 1), change(raw.length - 1), Buffer.concat([raw, Buffer.from('x')]), Buffer.alloc(0)]) {
    fs.writeFileSync(bad, data)
    await t.exception(open(bad), /Wrong password|isn’t a Sandio/)
    t.absent(fs.existsSync(into), 'leaves nothing behind')
  }
  const copy = await restore(t, p, file, room)
  await until(() => copy.current.writes === 'waiting')
  await copy.send('room.resume')
  await until(() => copy.current.writes === null, 'goes on alone')
  await copy.post('more')
  t.is(await bodies(copy), 'note,more')
  await copy.restart()
  t.is(await bodies(copy), 'note,more')
  const friend = await join(copy, new Peer(t, bootstrap, room, 'Friend'))
  await until(async () => await bodies(friend) === 'note,more')
})

test('nobody can give someone else a new log', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  const { renew } = require('../lib/rooms')
  const { append } = require('../lib/rooms')
  const mine = renew(friend.net, friend.current.key)
  await t.exception(friend.current.write({ t: 'member.writer', key: owner.key, ...mine }), 'signed by someone else')
  await t.exception(append(friend.base, { t: 'member.writer', key: friend.key, ...mine }), 'a log that is in use already')
  await friend.base.append({ t: 'member.writer', key: owner.key, writer: hex(Buffer.alloc(32, 7)), sig: mine.sig })
  await delay(500)
  t.is(owner.me.writer, hex(owner.base.local.key))
  t.is(owner.current.writes, null)
})
