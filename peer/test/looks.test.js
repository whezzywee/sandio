const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const { hex, bytes } = require('../lib/rules')
const { random, delay, saved, until, Peer, join } = require('./helpers/peer')

const last = (p, e, test = () => true) => p.events.filter(x => x.e === e && test(x)).pop()
const picture = n => Buffer.from(crypto.randomBytes(n))
const shows = (p, kind, data) => {
  const file = last(p, 'look')?.[kind]
  return !!file && fs.existsSync(file) && fs.readFileSync(file).equals(data)
}

async function blank(t, bootstrap, room, name = 'Phone') {
  const p = new Peer(t, bootstrap, room, name)
  await p.start([], bootstrap, null)
  return p
}

test('room pictures reach every member, now and later', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  const [icon, banner] = [picture(300000), picture(600 * 1024)]
  const set = (p, kind, data) => p.send('look', { kind, data: data && data.toString('base64') })

  await t.exception(set(friend, 'icon', icon), 'only admins')
  const big = owner.home + '/big'
  fs.writeFileSync(big, picture(3 * 1024 * 1024 + 1))
  await t.exception(owner.send('look', { kind: 'icon', data: null, file: big }), 'too large')
  t.absent(fs.existsSync(big))
  const film = picture(2 * 1024 * 1024)
  fs.writeFileSync(big, film)
  await owner.send('look', { kind: 'icon', data: null, file: big })
  await until(() => shows(friend, 'icon', film), 'a large moving picture')
  await t.exception(set(owner, 'cover', icon))
  await set(owner, 'icon', icon)
  await set(owner, 'banner', banner)
  await until(() => shows(friend, 'icon', icon) && shows(friend, 'banner', banner), 'both pictures')

  const forged = { ...owner.current.looks.now.icon, ts: Date.now() + 1000, by: friend.key }
  const { looks } = owner.current
  const real = looks.now.icon.hash
  for (const s of friend.current.looks.sessions) s.json({ t: 'have', icon: forged, banner: null })
  const own = friend.current.looks.sign('icon', Date.now() + 1000, hex(crypto.hash(icon)), icon.length)
  for (const s of friend.current.looks.sessions) s.json({ t: 'have', icon: own, banner: null })
  await delay(300)
  t.is(looks.now.icon.by, owner.key, 'a member cannot change it')
  t.is(looks.now.icon.hash, real)

  await friend.restart()
  t.ok(shows(friend, 'icon', icon), 'kept after a restart')
  await until(() => friend.link(owner), 'connected again')

  await owner.send('role', { key: friend.key, role: 'admin' })
  await until(() => friend.me?.role === 'admin', 'promotion')
  const next = picture(1000)
  await set(friend, 'icon', next)
  await until(() => shows(owner, 'icon', next), 'picture from the new admin')
  await owner.send('role', { key: friend.key, role: 'member' })
  await until(() => owner.current.looks.now.icon.by === owner.key, 'signed again by the owner')
  const late = await join(owner, new Peer(t, bootstrap, room, 'Late'))
  await until(() => shows(late, 'icon', next) && shows(late, 'banner', banner), 'someone who joined later')

  await set(owner, 'icon', null)
  await until(() => last(late, 'look').icon === null && last(friend, 'look').icon === null, 'taken away')
  t.ok(shows(late, 'banner', banner))
  const dir = late.current.looks.dir
  await late.send('room.leave')
  t.absent(fs.existsSync(dir), 'gone with the room')
})

test('another room can be read while one stays live', { timeout: 40000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const [one, two] = [saved(), saved()]
  const a = await new Peer(t, bootstrap, one, 'A').create()
  const b = await join(a, new Peer(t, bootstrap, one, 'B'))
  await a.send('room.create', { room: two, name: 'Two' })
  await until(() => a.link(b), 'live')
  const live = a.link(b)
  await a.send('room.view', { room: two.id })
  await until(() => last(a, 'messages', e => e.room === two.id), 'the other room\'s messages')
  t.alike(last(a, 'online').peers, [])
  t.is(a.link(b), live, 'the live link stays')
  await a.send('post', { room: two.id, channel: 'general', body: 'hi', id: random(16) })
  await until(() => last(a, 'messages', e => e.room === two.id && e.items.some(m => m.body === 'hi')), 'new message')
  await a.send('room.view', { room: one.id })
  await until(() => last(a, 'online', e => e.room === one.id)?.peers.includes(b.key), 'who is here')
  await b.engine.close()
  await until(() => !last(a, 'online').peers.length, 'left')
  await b.start([{ ...one, joining: true }]).catch(() => {})
  await a.send('room.view', { room: null })
  await t.exception(a.send('room.view', { room: random(8) }))
})

test('a scanned code only lets in the device that showed it', { timeout: 40000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const phone = await new Peer(t, bootstrap, room, 'Me').create()
  const pc = await blank(t, bootstrap, room, 'PC')
  const spy = await blank(t, bootstrap, room, 'Spy')
  const code = random(10)
  await t.exception(phone.send('device.invite', { code, peer: 'no' }))
  await t.exception(phone.send('device.invite', { code, peer: phone.key }))
  // Someone photographed the code and pretends to be the new PC.
  await spy.send('device.join', { code, name: 'PC', auto: true })
  await pc.send('device.join', { code, name: 'My PC', auto: true })
  await phone.send('device.invite', { code, peer: pc.key })
  await until(() => last(phone, 'pair')?.state === 'check', 'the PC')
  t.is(last(phone, 'pair').name, 'My PC')
  await delay(200)
  t.absent(last(pc, 'owner'), 'waits for the person')
  await phone.send('device.answer', { yes: true })
  await until(() => last(pc, 'pair')?.state === 'done' && last(phone, 'pair')?.state === 'done', 'signed in')
  t.alike(last(phone, 'devices').devices, [{ key: pc.key, name: 'My PC' }])
  t.absent(last(spy, 'owner'))
  await until(() => pc.me, 'rooms on the PC')
  t.is(pc.me.key, phone.key)
})
