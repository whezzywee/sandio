const test = require('brittle')
const skip = !!globalThis.Bare
const assert = !skip && process.getBuiltinModule('assert/strict')
const { group, connected, random, delay } = skip ? {} : require('./helpers/engine')

function scenario(name, run) {
  test(name, { skip, timeout: 120000 }, async t => {
    await run(t)
    t.pass(name)
  })
}

scenario('invite, two approvals, chat, channels and roles', async t => {
  const [a, b] = await group(t)
  const id = await b.post('hello')
  assert.equal((await a.message(id)).author, b.key)
  await b.send('edit', { id, body: 'hello again' })
  await a.message(id, m => m.edited && m.body === 'hello again')
  await b.post('duplicate', id)
  assert.deepEqual((await b.history()).map(m => m.body), ['hello again'])

  const news = { id: 'news', name: 'News', kind: 'text', locked: false }
  await assert.rejects(b.send('channel.add', news), /unauthorized/)
  await a.send('channel.add', news)
  await a.send('channel.edit', { id: 'news', name: 'Updates', locked: true })
  await b.wait('locked channel', () => b.status.channels.some(ch =>
    ch.id === 'news' && ch.name === 'Updates' && ch.locked))
  await assert.rejects(b.post('denied', random(16), 'news'), /unauthorized/)
  await assert.rejects(b.send('role', { key: b.key, role: 'admin' }), /unauthorized/)
  await a.send('role', { key: b.key, role: 'moderator' })
  await b.wait('promotion', () => b.status.role === 'moderator')
  const update = await b.post('announcement', random(16), 'news')
  await a.message(update, m => m.body === 'announcement', 'news')
  assert.deepEqual((await a.history('news')).map(m => m.id), [update])
  await a.send('delete', { id })
  await b.message(id, m => m.deleted)
  await a.send('channel.remove', { id: 'news' })
  await b.wait('channel removal', () => !b.status.channels.some(ch => ch.id === 'news'))
  await assert.rejects(b.history('news'), /Unknown channel/)
})

scenario('network interruption and offline sync through a third peer', async t => {
  const [a, b, c] = await group(t, 3)
  await a.stop()
  await c.stop()
  await b.wait('partition', () => !b.links.size)
  await a.start([])
  await c.start([])
  const x = await a.post('owner offline')
  const y = await c.post('author offline')
  assert.deepEqual((await a.history()).map(m => m.id), [x])
  assert.deepEqual((await c.history()).map(m => m.id), [y])
  assert.deepEqual(await b.history(), [])

  await c.stop()
  await c.start()
  await b.message(y)
  await c.stop()
  await b.wait('author gone', () => !b.link(c))
  await a.stop()
  await a.start()
  assert.equal((await a.message(y)).author, c.key)
  await b.message(x)
  await c.start()
  await c.message(x)
  const pages = await Promise.all([a.history(), b.history(), c.history()])
  assert.deepEqual(pages[0].map(m => m.id).sort(), [x, y].sort())
  assert.deepEqual(pages[1], pages[0])
  assert.deepEqual(pages[2], pages[0])
})

scenario('kill and restart mid-chat', async t => {
  const [a, b] = await group(t)
  const first = await b.post('before crash')
  await a.message(first)
  // The parent cannot know whether the final command committed. Retry its original id.
  const id = random(16)
  b.write(0, 0, { n: ++b.n, c: 'post', room: b.room.id, channel: 'general', id, body: 'in flight' })
  await b.stop(true)
  const missed = await a.post('while down')
  await a.wait('crashed peer disconnected', () => !a.link(b), 45000)
  await b.start()
  await connected(a, b)
  await b.post('in flight', id)
  await b.message(missed)
  await a.message(id)
  const last = await b.post('after recovery')
  await a.message(last)
  for (const p of [a, b]) {
    const items = await p.history()
    assert.deepEqual(items.map(m => m.id).sort(), [first, id, missed, last].sort())
    assert.equal(items.find(m => m.id === id).author, b.key)
  }
})

scenario('live link interruption and member removal', async t => {
  const [a, b, c] = await group(t, 3)
  const [oldA, oldB] = await connected(a, b)
  await a.send('link.close', { link: oldA })
  await b.wait('link closed', () => !b.links.has(oldB))
  await a.send('room.active', { room: null })
  await c.wait('owner inactive', () => !c.link(a))
  await a.send('room.active')
  const [newA, newB] = await connected(a, b)
  assert.notEqual(newA, oldA)
  assert.notEqual(newB, oldB)
  await connected(a, c)
  await b.message(await a.post('after reconnection'))
  await a.send('remove', { key: c.key, ban: true })
  for (const p of [a, b]) {
    await p.wait('revocation', () => p.status.bans.includes(c.key) &&
      !p.status.members.some(m => m.key === c.key) && !p.link(c))
  }
  await c.wait('both links gone', () => !c.link(a) && !c.link(b))
  // The log itself may reach them before the links close, which says more than the notice.
  await c.wait('removal notice', () => c.status.dropped || c.status.state === 'removed')
  assert.ok(!a.status.dropped && !b.status.dropped)
  const privateId = await a.post('after removal')
  await b.message(privateId)
  // The expelled writer may still have a stale, writable local view.
  const stale = random(16)
  if (c.status.state === 'open') {
    await c.post('stale', stale).catch(err => assert.match(err.message, /Not a member|not writable/))
  }
  await c.stop()
  await c.start(c.bootstrap, ['open', 'removed'])
  await c.wait('DHT reconnected', () => c.network?.dht)
  await delay(1000)
  await a.message(await b.post('still connected'))
  for (const p of [a, b]) {
    assert.ok(!p.link(c))
    assert.ok(!(await p.history()).some(m => m.id === stale))
  }
  assert.equal(c.opened.length, 0)
  assert.ok(!c.messages.some(e => e.order.includes(privateId)))
  if (c.status.state === 'removed') await assert.rejects(c.history(), /Unknown channel/)
  else assert.ok(!(await c.history()).some(m => m.id === privateId))
})

scenario('10 MiB ordered transfer with concurrent voice datagrams', async t => {
  const [a, b] = await group(t)
  const [out, input] = await connected(a, b)
  const { createHash, randomBytes } = process.getBuiltinModule('crypto')
  const source = randomBytes(10 * 1024 * 1024)
  const received = createHash('sha256')
  const window = 256 * 1024
  const block = 48 * 1024
  let credit = window
  let bytes = 0
  const voices = new Set()
  let sequence = 0
  a.packet = (kind, link, data) => {
    assert.equal(link, out)
    assert.equal(kind, 3)
    credit += data
    assert.ok(credit <= window)
  }
  b.packet = (kind, link, data) => {
    assert.equal(link, input)
    if (kind === 2) {
      assert.equal(data.length, 160)
      assert.equal(data[0], 1)
      const seq = data.readUInt16LE(1)
      assert.ok(seq < sequence)
      assert.ok(data.subarray(3).every(byte => byte === 1))
      if (bytes > 0 && bytes < source.length) voices.add(seq)
      return
    }
    assert.equal(kind, 1)
    assert.equal(data.length, Math.min(block, source.length - bytes))
    received.update(data)
    bytes += data.length
    b.write(3, input, data.length)
  }
  for (let pos = 0; pos < source.length; pos += block) {
    const chunk = source.subarray(pos, pos + block)
    await a.wait('ordered credit', () => credit >= chunk.length)
    if (pos % (4 * block) === 0) {
      await delay(10)
      const voice = Buffer.alloc(160, 1)
      voice.writeUInt16LE(sequence++, 1)
      a.write(2, out, voice)
    }
    credit -= chunk.length
    a.write(1, out, chunk)
  }
  await b.wait('payload', () => bytes === source.length)
  await a.wait('returned credit', () => credit === window)
  assert.equal(received.digest('hex'), createHash('sha256').update(source).digest('hex'))
  assert.ok(voices.size >= 2, 'multiple voice datagrams arrived during transfer')
  await a.message(await b.post('transfer complete'))
})
