const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const { hex, bytes, decide, deviceBinding, person } = require('../lib/rules')
const { random, delay, saved, until, Peer, join, approve } = require('./helpers/peer')

const last = (p, e, test = () => true) => p.events.filter(x => x.e === e && test(x)).pop()
const rooms = p => p.engine.community.rooms
const authorOf = async (p, id) => (await p.history()).items.find(m => m.id === id)?.author

// A phone that has never been used: no rooms, no owner.
async function blank(t, bootstrap, room) {
  const p = new Peer(t, bootstrap, room, 'Phone')
  await p.start([], bootstrap, null)
  return p
}

async function link(pc, phone, code = random(10)) {
  await pc.send('device.invite', { code })
  await phone.send('device.join', { code, name: 'Phone' })
  await until(() => last(pc, 'pair')?.state === 'check' && last(phone, 'pair')?.state === 'check', 'numbers')
  const [a, b] = [last(pc, 'pair'), last(phone, 'pair')]
  if (a.check !== b.check) throw new Error('Different numbers')
  await pc.send('device.answer', { yes: true })
  await phone.send('device.answer', { yes: true })
  await until(() => last(pc, 'pair')?.state === 'done' && last(phone, 'pair')?.state === 'done', 'linked')
}

// Short connections make Hyperswarm wait longer before the next one. Tests cannot.
async function reach(phone, pc) {
  phone.net.swarm.joinPeer(bytes(pc.key))
  await until(() => phone.engine.community.devices.open.has(pc.key), 'connection')
}

test('only a person can add their own devices to the log', t => {
  const people = [0, 1, 2].map(() => crypto.keyPair())
  const [owner, friend, phone] = people.map(p => hex(p.publicKey))
  const [w, wf, wp] = [random(32), random(32), random(32)]
  const context = w
  const meta = { name: 'R', channels: [{ id: 'general', name: 'G', kind: 'text', locked: false }], invite: null,
    members: [{ key: owner, name: 'O', role: 'owner', writer: w }, { key: friend, name: 'F', role: 'moderator', writer: wf }] }
  const sig = (pair, to, writer = wp) => hex(crypto.sign(deviceBinding(context, writer, to), pair.secretKey))
  const op = { t: 'device.add', key: phone, name: 'Phone', writer: wp, sig: sig(people[2], owner) }
  const run = (op, writer = w, m = meta, more) => decide(op, { meta: m, context, writer, length: 5, seq: 1, ...more })
  t.ok(run(op))
  t.absent(run(op, wf), 'signed for someone else')
  t.absent(run({ ...op, sig: sig(people[1], owner) }), 'signed by another key')
  t.absent(run({ ...op, sig: sig(people[2], owner, wf) }), 'signed for another writer')
  t.absent(run(op, w, meta, { banned: true }))
  t.absent(run(op, w, meta, { bound: friend }), 'writer belongs to someone')
  t.absent(run({ ...op, key: friend, sig: sig(people[1], owner) }), 'a member is not a device')
  t.absent(run({ ...op, name: 'bad\u202ename' }))
  const linked = run(op).changes.find(([k]) => k === 'meta')[1]
  t.is(person(linked, phone).key, owner)
  t.absent(run(op, w, linked), 'twice')
  t.absent(run({ ...op, key: random(32) }, wp, linked), 'a device cannot add devices')
  t.absent(run({ t: 'member.leave' }, wp, linked), 'a device cannot leave for its person')
  t.absent(run({ t: 'device.remove', key: phone }, wf, linked), 'someone else')
  t.absent(run({ t: 'member.add', key: phone, name: 'X', writer: random(32), sig: '' }, wf, linked))
  t.alike(run({ t: 'device.remove', key: phone }, wp, linked).remove, [wp])
  t.is(run({ t: 'device.remove', key: phone }, wp, linked).changes.find(([k]) => k === 'meta')[1].left, phone)
  const msg = run({ t: 'msg', id: random(16), channel: 'general', body: 'hi', ts: 1 }, wp, linked)
  t.is(msg.changes[0][1].author, owner)
  const full = { ...meta, members: [{ ...meta.members[0], devices: [1, 2, 3, 4].map(() => ({ key: random(32), name: 'D', writer: random(32) })) }, meta.members[1]] }
  t.absent(run(op, w, full), 'at most four')

  // Banning a person covers their devices, and lifting the ban lifts both.
  const theirs = { ...meta, members: [meta.members[0], { ...meta.members[1], devices: [{ key: phone, name: 'P', writer: wp }] }] }
  const ban = run({ t: 'member.remove', key: friend, ban: true }, w, theirs)
  t.alike(ban.remove, [wf, wp])
  const bans = new Map(ban.changes.filter(([k]) => k.startsWith('ban!')))
  t.is(bans.get('ban!' + phone), friend)
  t.absent(run({ t: 'member.unban', key: phone }, w, meta, { banned: bans.get('ban!' + phone) }))
  t.alike(run({ t: 'member.unban', key: friend }, w, meta, { banned: bans.get('ban!' + friend) }).changes,
    [['ban!' + friend, null], ['ban!' + phone, null]])
})

// On one home network a faster connection takes over just when the numbers appear.
test('linking survives a better connection and a lost one', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const pc = await new Peer(t, bootstrap, room, 'Owner').create()
  const phone = await blank(t, bootstrap, room)
  const local = async (p, bind, port) => {
    Object.assign(p.net, { bind, port })
    p.net.network({ lan: true })
    await until(() => p.net.lan.timer, 'bind')
    return p.net.lan.port
  }
  const port = await local(pc, '127.0.0.1', 0)
  await local(phone, '127.0.0.2', port)
  const state = p => last(p, 'pair')?.state
  const numbers = p => last(p, 'pair').check
  const code = random(10)
  await pc.send('device.invite', { code })
  await phone.send('device.join', { code, name: 'Phone', peer: pc.key, auto: true })
  await until(() => state(pc) === 'check' && state(phone) === 'check', 'numbers')
  const beacon = Buffer.from([...phone.net.lan.beacons][0], 'hex')
  for (let i = 0; i < 4; i++) {
    phone.net.lan.udp.send(beacon, port, '127.0.0.1')
    await delay(100)
  }
  t.absent(pc.events.concat(phone.events).some(e => e.e === 'pair' && e.state === 'ended'), 'still linking')
  await until(() => numbers(pc) === numbers(phone), 'same numbers')

  // The connection breaks. The same device comes back and the numbers are compared again.
  const old = numbers(pc)
  for (const s of pc.net.sessions.values()) pc.net.drop(s)
  await until(() => numbers(pc) !== old && numbers(pc) === numbers(phone), 'new numbers')
  t.is(state(pc), 'check')
  t.absent(last(pc, 'devices'), 'nothing was shared')
  await pc.send('device.answer', { yes: true })
  await until(() => state(pc) === 'done' && state(phone) === 'done', 'linked')
  await until(() => phone.me, 'rooms on the phone')
  t.is(last(pc, 'devices').devices[0].key, phone.key)
})

test('linked devices on one local DHT', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const whole = t // Outlives the parts below.
  const pc = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(pc, new Peer(t, bootstrap, room, 'Friend'))
  const before = random(16)
  await pc.post('before the phone', before)
  let phone = await blank(t, bootstrap, room)

  await t.test('a wrong code and a refusal share nothing', async t => {
    const code = random(10)
    await pc.send('device.invite', { code })
    await phone.send('device.join', { code: random(10), name: 'Phone' })
    phone.engine.community.devices.pairing.topic = null
    phone.net.swarm.joinPeer(bytes(pc.key))
    await delay(300)
    t.absent(last(pc, 'pair') || last(phone, 'pair'))
    await phone.send('device.cancel')
    phone.events.length = 0
    await phone.send('device.join', { code, name: 'Phone' })
    await until(() => last(pc, 'pair')?.state === 'check', 'numbers')
    t.is(last(pc, 'pair').name, 'Phone')
    await phone.send('device.answer', { yes: true })
    await delay(50)
    t.absent(last(phone, 'owner'))
    await pc.send('device.answer', { yes: false })
    await until(() => last(phone, 'pair')?.state === 'ended', 'refused')
    t.absent(last(phone, 'owner') || last(phone, 'rooms') || last(pc, 'devices'))
    await t.exception(pc.send('device.answer', { yes: true }))
  })

  await t.test('the phone gets the rooms, history and role, and writes as the same person', async t => {
    await link(pc, phone)
    t.is(last(phone, 'owner').key, pc.key)
    t.is(last(phone, 'owner').name, 'Owner')
    t.alike(last(pc, 'devices').devices, [{ key: phone.key, name: 'Phone' }])
    await until(() => phone.me, 'rooms on the phone')
    t.is(phone.me.key, pc.key)
    t.is(phone.me.role, 'owner')
    await phone.send('room.active')
    t.is(await authorOf(phone, before), pc.key)
    const id = random(16)
    await phone.post('from the phone', id)
    await until(() => friend.has(id), 'message at the friend')
    t.is(await authorOf(friend, id), pc.key)
    await pc.send('edit', { id, body: 'edited on the PC' })
    await until(async () => (await phone.history()).items.some(m => m.body === 'edited on the PC'), 'edit')
    await until(() => phone.link(friend)?.room.member && friend.link(phone) && pc.link(phone), 'live links')
    t.is(friend.current.meta.members.length, 2)
    const status = last(friend, 'room')
    t.alike(status.members.find(m => m.key === pc.key).devices, [{ key: phone.key, name: 'Phone' }])
    t.is(last(phone, 'room').me, pc.key)
    t.absent(friend.base.system.pendingIndexers.length)
    await t.exception(phone.send('room.create', { room: saved(), name: 'No' }))
    await t.exception(phone.send('device.invite', { code: random(10) }))
  })

  await t.test('rooms added and left on the PC follow, also after a restart', async t => {
    const second = saved()
    await pc.send('room.create', { room: second, name: 'Second' })
    await until(() => last(phone, 'rooms').rooms.length === 2, 'second room')
    const list = last(phone, 'rooms').rooms
    t.is(list.length, 2)
    t.is(list.find(r => r.id === second.id).secret, second.secret)
    const owner = last(phone, 'owner')
    await phone.engine.close()
    const third = saved()
    await pc.send('room.create', { room: third, name: 'Third' })
    await pc.send('room.leave', { room: second.id })
    phone.events.length = 0
    await phone.engine.command({ c: 'init', v: 1, home: phone.home, name: 'Owner', lan: false, bootstrap,
      rooms: list, active: room.id, seed: phone.seed, owner: { key: owner.key, topic: owner.topic } })
    t.ok(phone.me, 'opens from its own copy')
    await until(() => rooms(phone).get(third.id)?.me && !rooms(phone).has(second.id), 'same rooms again')
    await until(() => last(phone, 'rooms')?.rooms.map(r => r.id).sort().join() === [room.id, third.id].sort().join(), 'list')
    await pc.send('room.leave', { room: third.id })
    await until(() => !rooms(phone).has(third.id), 'third room gone')
  })

  await t.test('a stranger in the log is not trusted with rooms', async t => {
    const other = await blank(t, bootstrap, room)
    const { devices } = pc.engine.community
    t.absent(devices.peers.includes(other.key) || devices.peers.includes(friend.key))
    other.engine.community.devices.owner = { key: pc.key, topic: devices.topic }
    other.engine.community.devices.update()
    other.net.swarm.joinPeer(bytes(pc.key))
    await delay(500)
    t.absent(last(other, 'rooms') || rooms(other).size)
  })

  await t.test('unlinking on the PC ends it everywhere at once', async t => {
    await reach(phone, pc)
    await pc.send('device.unlink', { key: phone.key })
    t.ok(last(phone, 'unlinked'))
    t.alike(last(pc, 'devices').devices, [])
    await until(() => !friend.current.meta.members.some(m => m.devices?.length), 'removed at the friend')
    await until(() => !friend.link(phone) && !pc.link(phone), 'links closed')
    const secret = random(16)
    await pc.post('after unlinking', secret)
    await until(() => friend.has(secret), 'friend')
    await delay(200)
    t.absent(await phone.has(secret))
  })

  await t.test('a phone unlinked while it was offline hears about it later', async t => {
    phone = await blank(t, bootstrap, room)
    await link(pc, phone)
    await until(() => last(phone, 'rooms'), 'rooms')
    const [{ rooms: list }, { key, topic }] = [last(phone, 'rooms'), last(phone, 'owner')]
    await phone.engine.close()
    await until(() => !pc.net.sessions.has(phone.key), 'offline')
    await pc.send('device.unlink', { key: phone.key })
    t.absent(pc.me.devices.length)
    phone.events.length = 0
    await phone.engine.command({ c: 'init', v: 1, home: phone.home, name: 'Owner', lan: false, bootstrap,
      rooms: list, active: room.id, seed: phone.seed, owner: { key, topic } })
    phone.net.swarm.joinPeer(bytes(pc.key))
    await until(() => last(phone, 'unlinked'), 'news')
  })

  await t.test('unlinking on the phone, then linking a new one', async t => {
    phone = await blank(t, bootstrap, room)
    await link(pc, phone)
    await until(() => phone.me, 'rooms')
    await phone.send('device.unlink')
    t.ok(last(phone, 'unlinked'))
    await until(() => !last(pc, 'devices').devices.length && !pc.me.devices.length, 'removed on the PC')
    phone = await blank(whole, bootstrap, room)
    await link(pc, phone)
    await until(() => phone.me, 'rooms again')
  })

  await t.test('banning a person removes their devices, and a moderator approves from a phone', async t => {
    const theirs = await blank(t, bootstrap, room)
    await link(friend, theirs)
    await until(() => theirs.me, 'friend\'s phone')
    await phone.send('room.active')
    // The PC is on, but only the phone has this room open.
    await pc.send('room.active', { room: null })
    const guest = new Peer(t, bootstrap, room, 'Guest')
    await guest.start()
    await guest.send('room.add', { room })
    await approve(phone, guest)
    await until(() => pc.current.meta.members.length === 3, 'guest on the PC')
    await pc.send('remove', { key: friend.key, ban: true })
    await until(() => !pc.net.sessions.has(theirs.key) && !pc.net.sessions.has(friend.key), 'connections')
    t.absent(person(pc.current.meta, theirs.key))
    t.alike(last(pc, 'room').bans, [friend.key])
  })
})

test('a linked phone approves someone while the PC is closed', { timeout: 30000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const pc = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(pc, new Peer(t, bootstrap, room, 'Friend'))
  const phone = await blank(t, bootstrap, room)
  await link(pc, phone)
  await until(() => phone.me, 'rooms on the phone')
  await phone.send('room.active')
  await until(() => phone.link(friend), 'live link')
  pc.kept = pc.saved
  await pc.engine.close()
  const late = await join(phone, new Peer(t, bootstrap, room, 'Late'))
  await until(() => friend.current.meta.members.length === 3, 'new member at the friend')
  t.is(late.me.role, 'member')
  await pc.start([pc.kept], bootstrap)
  await phone.send('search')
  await until(() => phone.link(pc) && late.link(pc), 'the PC is back')
})

test('a profile is the same on all devices, whatever room is open', { timeout: 58000 }, async t => {
  const fs = process.getBuiltinModule('fs')
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const pc = await new Peer(t, bootstrap, room, 'Ann').create()
  const friend = await join(pc, new Peer(t, bootstrap, room, 'Ben'))
  const phone = await blank(t, bootstrap, room)
  const set = async (p, text, changed) => {
    fs.writeFileSync(p.home + '/own', text)
    await p.send('profile.set', { file: p.home + '/own', changed })
  }
  const text = e => fs.readFileSync(e.file, 'utf8')
  await set(pc, 'default', 0)
  await set(friend, 'ben', 9)
  await link(pc, phone)
  await reach(phone, pc)
  await until(() => last(phone, 'profile'), 'the first one')
  t.is(last(phone, 'profile').changed, 1)
  t.is(text(last(phone, 'profile')), 'default')
  await set(phone, 'default', 1)
  await until(() => last(pc, 'profile')?.changed === 1)
  await set(pc, 'default', 1)
  // Larger than one message, from the phone, while the PC has no room open.
  await pc.send('room.active', { room: null })
  const big = 'x'.repeat(300000)
  await set(phone, big, 50)
  await until(() => last(pc, 'profile')?.changed === 50)
  t.is(text(last(pc, 'profile')), big)
  await set(pc, big, 50)
  await set(pc, 'older', 20)
  await until(() => last(pc, 'profile', e => e !== last(phone, 'profile')))
  await delay(300)
  t.is(last(phone, 'profile').changed, 1, 'an older one does not win')
  t.absent(last(friend, 'profile'), 'friends are not part of this')
})
