const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const fs = globalThis.Bare ? require('bare-fs') : require('fs')
const { random, delay, saved, until, Peer, join } = require('./helpers/peer')

const last = (p, e, check = () => true) => p.events.filter(x => x.e === e && check(x)).pop()
const bytes = n => Buffer.from(crypto.randomBytes(n))

async function room(t, count) {
  const { bootstrap } = await testnet(3, t)
  const r = saved()
  const owner = await new Peer(t, bootstrap, r, 'Owner').create()
  const list = [owner]
  for (let i = 1; i < count; i++) list.push(await join(owner, new Peer(t, bootstrap, r, 'User ' + i)))
  await owner.send('channel.add', { id: 'files', name: 'Files', locked: false, kind: 'vault' })
  await until(() => list.every(p => last(p, 'room', e => e.channels.some(c => c.id === 'files'))), 'vault')
  return list
}

async function add(p, name, data, args = {}) {
  const file = p.home + '/' + name
  fs.writeFileSync(file, data)
  const id = random(16)
  await p.send('vault.add', { id, vault: 'files', path: file, name, ...args })
  await until(() => last(p, 'vault.job', e => e.id === id && e.state !== 'adding'), 'adding ' + name)
  return { id, file, job: last(p, 'vault.job', e => e.id === id) }
}

const list = async (p, folder, args) => p.send('vault.list', { vault: 'files', folder, ...args })
const sees = (p, id, folder) => until(async () => (await list(p, folder)).items.some(i => i.id === id), 'item at ' + p.name)

async function readAll(p, id, size) {
  const parts = []
  for (let at = 0; at < size;) {
    const { data } = await p.send('vault.read', { id, offset: at, length: 200000 })
    const part = Buffer.from(data, 'base64')
    parts.push(part)
    at += part.length
  }
  return Buffer.concat(parts)
}

test('a vault keeps folders and files in order', { timeout: 58000 }, async t => {
  const [a, b, c] = await room(t, 3)
  const folder = random(16)
  const inner = random(16)
  await b.send('vault.folder', { id: folder, vault: 'files', name: 'Trips' })
  await b.send('vault.folder', { id: inner, vault: 'files', parent: folder, name: 'Summer' })
  const zed = await add(b, 'Zed.txt', bytes(10))
  const abc = await add(b, 'abc.bin', bytes(300000), { parent: folder })
  t.is(zed.job.state, 'added')
  await sees(a, zed.id)
  t.alike((await list(a)).items.map(i => i.name), ['Trips', 'Zed.txt'])
  await sees(a, abc.id, folder)
  const page = await list(a, folder, { limit: 1 })
  t.alike(page.items.map(i => i.name), ['Summer'])
  t.alike(page.trail, [{ id: folder, name: 'Trips', author: page.trail[0].author }])
  t.ok(/^[0-9a-f]{64}$/.test(page.trail[0].author), 'who made the folder')
  t.alike((await list(a, folder, { limit: 1, after: page.next })).items.map(i => i.name), ['abc.bin'])
  t.alike((await a.send('vault.find', { vault: 'files', text: 'ABC' })).items.map(i => i.id), [abc.id])
  t.is(last(a, 'vault').items, 4)
  t.is(last(a, 'vault').size, 300010)

  await until(async () => (await list(c)).items.length === 2, 'folders at the third')
  await c.send('vault.edit', { id: zed.id, name: 'First.txt', parent: inner })
  await t.exception(a.send('vault.edit', { id: folder, name: 'Trips', parent: inner }), 'not into itself')
  await t.exception(c.send('vault.edit', { id: inner, name: 'a/b', parent: null }), 'bad name')
  await t.exception(c.send('vault.remove', { id: abc.id }), 'not theirs')
  await t.exception(c.send('vault.remove', { id: folder }), 'nor the folder')
  await t.exception(c.send('vault.folder', { id: random(16), vault: 'general', name: 'No' }), 'not a vault')
  await until(async () => (await list(b, inner)).items.length === 1, 'moved file')
  t.is((await list(b, inner)).items[0].name, 'First.txt')
  await b.send('vault.remove', { id: folder })
  await until(async () => !(await list(a)).items.length, 'all gone')
  t.is(last(a, 'vault').items, 0)
  t.is(last(a, 'vault').size, 0)
  t.ok(fs.existsSync(abc.file), 'the real file stays')
  await a.send('channel.edit', { id: 'files', name: 'Files', locked: true })
  await until(() => last(b, 'room').channels.find(x => x.id === 'files').locked, 'locked')
  await t.exception(b.send('vault.folder', { id: random(16), vault: 'files', name: 'No' }), 'locked')
})

test('files stream, stay out of reach without permission, and spread', { timeout: 58000 }, async t => {
  const [a, b, c] = await room(t, 3)
  const data = bytes(3000000)
  const thumb = bytes(5000)
  const { id, file } = await add(b, 'movie.mp4', data, { thumb: thumb.toString('base64') })
  await sees(a, id)
  await sees(c, id)
  t.absent((await list(a)).items[0].path)
  t.is((await list(b)).items[0].path, file)
  await a.send('vault.who', { ids: [id] })
  await until(() => last(a, 'vault.online')?.files[0][1] === 1, 'who has it')

  const { data: part } = await a.send('vault.read', { id, offset: 2500000, length: 1000 })
  t.ok(Buffer.from(part, 'base64').equals(data.subarray(2500000, 2501000)), 'from the middle')
  t.ok((await readAll(a, id, data.length)).equals(data), 'the whole file')
  const preview = (await a.send('vault.thumb', { id })).path
  t.ok(fs.readFileSync(preview).equals(thumb))

  const dir = c.home + '/saved'
  await c.send('vault.save', { id, dir })
  await until(() => last(c, 'vault.job', e => e.state === 'saved'), 'saving')
  t.ok(fs.readFileSync(dir + '/movie.mp4').equals(data))
  t.absent(fs.existsSync(dir + '/movie.mp4.part'))
  await until(() => last(a, 'vault.online')?.files[0][1] === 2, 'two people have it')

  // The person who added it leaves. Whoever saved it carries on.
  await b.engine.close()
  await a.restart()
  await until(() => a.link(c), 'connected')
  t.ok((await readAll(a, id, data.length)).equals(data), 'from the one who saved it')

  // A hash alone opens nothing.
  const secret = bytes(1000)
  fs.writeFileSync(c.home + '/other', secret)
  const { rootOf } = require('../lib/vault')
  const hash = rootOf(1000, crypto.hash(secret))
  await c.current.vault.keepMap(hash, crypto.hash(secret))
  await c.current.vault.hold(hash, c.home + '/other', 1000)
  t.absent(await c.current.vault.state(hash))

  fs.appendFileSync(dir + '/movie.mp4', 'x')
  t.absent((await list(c)).items[0].path, 'changed since')
})

test('wrong pieces are refused and an interrupted save goes on', { timeout: 58000 }, async t => {
  const [a, b, c] = await room(t, 3)
  const data = bytes(4000000)
  const { id } = await add(b, 'big.iso', data)
  await sees(a, id)
  await sees(c, id)
  await c.send('vault.save', { id, dir: c.home + '/saved' })
  await until(() => last(c, 'vault.job', e => e.state === 'saved'), 'first copy')
  const { vault } = c.current
  const { local } = vault
  let lies = 0
  vault.local = async (hash, n) => {
    lies++
    const buf = Buffer.from(await local.call(vault, hash, n))
    buf[0] ^= 1
    return buf
  }
  await a.send('vault.save', { id, dir: a.home + '/saved' })
  await until(() => last(a, 'vault.job', e => e.state === 'saved'), 'saving past the wrong ones')
  t.ok(fs.readFileSync(a.home + '/saved/big.iso').equals(data))
  t.ok(lies, 'some were wrong')

  // Starts again from what is already there.
  const p = a.current.vault
  const item = await p.item(id)
  await p.drop(item.hash)
  fs.rmSync(a.home + '/saved/big.iso')
  fs.writeFileSync(a.home + '/saved/big.iso.part', data.subarray(0, 2000000))
  await p.keepMap(item.hash, crypto.hash(Buffer.alloc(0)))
  p.resume = [{ id, path: a.home + '/saved/big.iso' }]
  p.write()
  a.events.length = 0
  await a.restart()
  await until(() => last(a, 'vault.job', e => e.state === 'saved'), 'going on')
  t.ok(fs.readFileSync(a.home + '/saved/big.iso').equals(data))

  // Leaving in the middle of a save takes the half with it, and only that.
  const other = await add(b, 'half.iso', bytes(1000000))
  await sees(c, other.id)
  c.current.vault.resume = [{ id: other.id, path: c.home + '/saved/half.iso' }]
  fs.writeFileSync(c.home + '/saved/half.iso.part', 'half')
  await c.send('room.leave')
  t.absent(fs.existsSync(c.home + '/saved/half.iso.part'))
  t.ok(fs.existsSync(c.home + '/saved/big.iso'))

  await a.send('vault.stop', { id: random(16) })
  await b.engine.close()
  await c.engine.close()
  fs.rmSync(a.home + '/saved/big.iso')
  await t.exception(a.send('vault.read', { id, offset: 0, length: 10 }), /online/)
})
