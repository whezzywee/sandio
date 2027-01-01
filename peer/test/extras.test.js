const test = require('brittle')
const testnet = require('hyperdht/testnet')
const { saved, delay, until, random, Peer, join } = require('./helpers/peer')

const now = (p, room = p.room.id) => p.events.filter(x => x.e === 'extras' && x.room === room).pop() ??
  { roles: [], given: {}, voice: {}, status: {} }
const extra = (p, k, v) => p.send('extra', { k, v })

test('roles and statuses reach everyone, and only from those who may set them', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  const [id, second] = [random(8), random(8)]
  const role = { name: 'Chef', color: 0xffb27a, icon: '🍕', at: 1 }
  const art = { name: 'Art', color: 0, icon: 'b64:' + 'A'.repeat(31000), at: 2 }

  await extra(owner, 'role:' + id, role)
  await extra(owner, 'role:' + second, art)
  await extra(owner, 'member:' + friend.key, [id, second])
  await extra(friend, 'voice:voice', 'Movie night 🎬')
  await friend.send('status', { text: 'Out for a walk' })
  await until(() => now(friend).given[friend.key]?.length === 2 && now(owner).status[friend.key], 'everything')
  t.alike(now(friend).roles, [{ id, ...role }, { id: second, ...art }])
  t.is(now(owner).voice.voice, 'Movie night 🎬')
  t.is(now(owner).status[friend.key], 'Out for a walk')

  await t.exception(extra(friend, 'role:' + id, null), 'a member cannot remove a role')
  await t.exception(extra(friend, 'member:' + friend.key, []), 'or give one')
  await t.exception(extra(owner, 'status:' + friend.key, 'x'), 'nobody else’s status')
  for (const [k, v] of [['role:x', role], ['role:' + id, { ...role, color: -1 }], ['role:' + id, { ...role, name: '' }],
    ['role:' + id, { ...role, icon: 'b64:<svg' }], ['voice:voice', 'x'.repeat(81)], ['voice:voice', 'a\nb'],
    ['constructor:x', ''], ['status:' + owner.key, 5], [null, '']]) await t.exception(extra(owner, k, v), String(k))

  // Records that the app would never make.
  const mine = friend.current.extras
  const bad = [mine.sign('role:' + id, null, Date.now() + 1000), mine.sign('status:' + owner.key, 'forged', Date.now()),
    { ...mine.sign('status:' + owner.key, 'forged', Date.now()), by: owner.key },
    mine.sign('voice:voice', 'later', Date.now() + 3 * 86400000)]
  for (const s of mine.sessions) s.json({ t: 'have', list: bad })
  await delay(300)
  t.is(now(owner).roles.length, 2)
  t.absent(now(owner).status[owner.key])
  t.is(now(owner).voice.voice, 'Movie night 🎬')

  await extra(owner, 'role:' + second, null)
  await until(() => now(friend).roles.length === 1 && now(friend).given[friend.key].join() === id, 'a role is gone')
  await friend.send('status', { text: '' })
  await until(() => !now(owner).status[friend.key], 'status cleared')
  await friend.send('status', { text: 'Back' })

  await friend.restart()
  t.is(now(friend).roles.length, 1, 'kept after a restart')
  await until(() => friend.link(owner), 'connected again')

  // Someone who comes later trusts what a former admin chose, because a current one signs it again.
  await owner.send('role', { key: friend.key, role: 'admin' })
  await until(() => friend.me.role === 'admin', 'admin')
  await extra(friend, 'role:' + second, { ...art, name: 'Late' })
  await until(() => now(owner).roles.length === 2)
  await owner.send('role', { key: friend.key, role: 'member' })
  const late = await join(owner, new Peer(t, bootstrap, room, 'Late'))
  await until(() => now(late).roles.length === 2 && now(late).status[friend.key] === 'Back', 'someone who joined later')

  // The status comes along into a new room.
  const other = { ...saved() }
  await friend.engine.command({ c: 'room.create', room: other, name: 'Second' })
  t.is(now(friend, other.id).status[friend.key], 'Back')
})

test('deleting an account hands over its rooms and leaves them', { timeout: 50000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const first = await join(owner, new Peer(t, bootstrap, room, 'First'))
  const second = await join(owner, new Peer(t, bootstrap, room, 'Second'))
  await owner.send('role', { key: second.key, role: 'moderator' })
  await until(() => second.me.role === 'moderator' && first.current.meta.members.length === 3)
  await owner.send('account.leave')
  await until(() => second.me.role === 'owner' && second.current.meta.members.length === 2 &&
    first.current.meta.members.length === 2, 'handed over and gone', 15000)
  await first.post('still works')
  await second.send('room.name', { name: 'Ours' })
  await until(() => first.current.meta.name === 'Ours', 'the room goes on', 15000)
  t.is(first.me.role, 'member')

  // The app ends right after it.
  await first.send('account.leave')
  await first.engine.close()
  await until(() => second.current.meta.members.length === 1, 'heard the goodbye', 5000)
})
