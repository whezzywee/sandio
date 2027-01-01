const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const { hex } = require('../lib/rules')
const { saved, delay, until, Peer, join } = require('./helpers/peer')

const picture = n => Buffer.from(crypto.randomBytes(n))
const list = p => p.events.filter(x => x.e === 'emojis').pop()?.list ?? []
const names = p => list(p).map(x => x.name).join()
const shows = (p, name, data) => {
  const one = list(p).find(x => x.name === name)
  return !!one && fs.existsSync(one.file) && fs.readFileSync(one.file).equals(data)
}
const add = (p, name, data) => p.send('emoji.add', { name, data: data.toString('base64') })

test('emojis reach everyone, and each person keeps their own', { timeout: 58000 }, async t => {
  const { bootstrap } = await testnet(3, t)
  const room = saved()
  const owner = await new Peer(t, bootstrap, room, 'Owner').create()
  const friend = await join(owner, new Peer(t, bootstrap, room, 'Friend'))
  const [wave, party] = [picture(90000), picture(512 * 1024)]

  await add(friend, 'wave', wave)
  await add(owner, 'party', party)
  await until(() => shows(owner, 'wave', wave) && shows(friend, 'party', party), 'both emojis')
  t.is(list(owner).find(x => x.name === 'wave').by, friend.key)

  for (const bad of ['a', 'Wave', 'a b', 'x'.repeat(33), '../x', null]) await t.exception(add(owner, bad, wave), 'name')
  await t.exception(add(owner, 'big', picture(512 * 1024 + 1)), 'too large')
  await t.exception(add(owner, 'wave', party), 'taken')
  await t.exception(friend.send('emoji.remove', { name: 'party' }), 'a member cannot remove it')

  // Records that the app would never make.
  const mine = friend.current.emojis
  const bad = [
    mine.sign('party', owner.key, Date.now() + 1000, hex(crypto.hash(Buffer.alloc(0))), 0),
    { ...mine.sign('forged', friend.key, Date.now(), hex(crypto.hash(wave)), wave.length), by: owner.key, of: owner.key },
    { ...mine.sign('later', friend.key, Date.now() + 3 * 86400000, hex(crypto.hash(wave)), wave.length) }
  ]
  for (const s of mine.sessions) s.json({ t: 'have', list: bad })
  await delay(300)
  t.is(names(owner), 'wave,party')

  await friend.restart()
  t.ok(shows(friend, 'party', party) && shows(friend, 'wave', wave), 'kept after a restart')
  await until(() => friend.link(owner), 'connected again')
  const late = await join(owner, new Peer(t, bootstrap, room, 'Late'))
  await until(() => shows(late, 'wave', wave) && shows(late, 'party', party), 'someone who joined later')

  await owner.send('emoji.remove', { name: 'wave' })
  await until(() => names(friend) === 'party' && names(late) === 'party', 'removed by the owner')
  await add(friend, 'wave', party)
  await until(() => shows(late, 'wave', party), 'added again')
  await friend.send('emoji.remove', { name: 'wave' })
  await until(() => names(owner) === 'party' && names(late) === 'party', 'removed by its person')

  await add(late, 'stays', wave)
  await until(() => shows(owner, 'stays', wave) && shows(friend, 'stays', wave))
  await owner.send('remove', { key: late.key, ban: false })
  await until(() => list(friend).find(x => x.name === 'stays')?.by === owner.key, 'taken over by the owner')
  t.ok(shows(friend, 'stays', wave))
})
