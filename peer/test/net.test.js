const test = require('brittle')
const testnet = require('hyperdht/testnet')
const crypto = require('hypercore-crypto')
const b4a = require('b4a')
const Protomux = require('protomux')
const Net = require('../lib/net')
const Engine = require('../lib/engine')
const { Decoder, encode, WINDOW } = require('../lib/ipc')
// Peers that know each other's version may use four windows.
const FULL = 4 * WINDOW
const { accepts, networks } = require('../lib/lan')

const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

async function until(predicate, message, ms = 10000) {
  const end = Date.now() + ms
  while (!predicate()) {
    if (Date.now() >= end) throw new Error('Timed out waiting for ' + message)
    await delay(10)
  }
}

function peer(t, bootstrap = [], bind = '127.0.0.1', port = 0) {
  const lan = !bootstrap.length
  const events = []
  const packets = []
  const replicas = []
  const io = {
    event: event => events.push(event),
    send: (kind, link, data) => packets.push({ kind, link, data })
  }
  const seed = crypto.randomBytes(32)
  const net = new Net({ seed, lan, bootstrap, port, active: 'home' }, io, bind)
  t.teardown(() => net.close())
  return {
    net, seed, events, packets, replicas, io,
    get link() { return net.links.open.values().next().value },
    join(topic, members, admit) {
      net.join('home', {
        memberTopic: topic, members: () => members, admit,
        replicate(conn, mux, key) {
          if (mux !== Protomux.from(conn)) throw new Error('Multiple multiplexers')
          replicas.push(key)
        }
      })
    },
    send(kind, data) { net.links.receive(kind, this.link.id, data) }
  }
}

async function pair(t, dht = false) {
  const bootstrap = dht ? (await testnet(3, t)).bootstrap : []
  const a = peer(t, bootstrap)
  const b = peer(t, bootstrap)
  const topic = crypto.randomBytes(32)
  const members = [a.net.key, b.net.key]
  a.join(topic, members)
  if (dht) await a.net.swarm.flush()
  b.join(topic, members)
  if (!dht) {
    await until(() => a.net.lan.timer && b.net.lan.timer, 'LAN bind')
    a.net.lan.dial('127.0.0.1:' + b.net.lan.port)
  }
  await until(() => a.link && b.link, 'both links')
  return { a, b, members, topic }
}

test('framing survives arbitrary splits and coalesced frames', t => {
  const values = [[0, 0, { n: 1, c: 'name', name: '海' }], [1, 42, b4a.alloc(65536, 55)],
    [2, 42, b4a.from([1, 8])], [3, 42, WINDOW]]
  const bytes = b4a.concat(values.map(args => encode(...args)))
  const got = []
  const decoder = new Decoder((...args) => got.push(args))
  for (let i = 0; i < bytes.length; i += 17) decoder.push(bytes.subarray(i, i + 17))
  decoder.end()
  t.alike(got, values)
  t.is(b4a.readUInt32LE(bytes, 0), encode(...values[0]).length - 4)
})

test('malformed, truncated and oversized IPC is rejected', t => {
  const bad = [
    [0, 0, 0, 0], [1, 0, 16, 0], [1, 0], [3, 0, 0, 0, 0, 123],
    [2, 0, 0, 0, 0, 123], [4, 0, 0, 0, 0, 34, 255, 34],
    [5, 0, 0, 0, 9, 0, 0, 0, 0], [5, 0, 0, 0, 1, 0, 0, 0, 0],
    [6, 0, 0, 0, 2, 0, 0, 0, 0, 7], [6, 0, 0, 0, 3, 0, 0, 0, 0, 1],
    [9, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0]
  ]
  for (const [kind, size] of [[1, 65537], [2, 1101]]) {
    const bytes = b4a.alloc(9 + size, 1)
    b4a.writeUInt32LE(bytes, 5 + size, 0)
    bytes[4] = kind
    bad.push(bytes)
  }
  for (const data of bad) {
    const decoder = new Decoder(() => t.fail('accepted bad IPC'))
    t.exception(() => {
      decoder.push(b4a.from(data))
      decoder.end()
    })
  }
})

test('identity, relay overrides and commands', async t => {
  const events = []
  const engine = new Engine({ event: e => events.push(e) })
  t.teardown(() => engine.close())
  const { bootstrap } = await testnet(3, t)
  const seed = crypto.randomBytes(32)
  const relay = crypto.keyPair().publicKey
  await engine.command({ c: 'init', v: 1, seed: b4a.toString(seed, 'hex'), rooms: [], lan: false,
    bootstrap, relays: [b4a.toString(relay, 'hex')] })
  const swarm = engine.net.swarm
  t.alike(swarm.keyPair.publicKey, crypto.keyPair(seed).publicKey)
  t.is(events.find(e => e.e === 'ready').key, b4a.toString(swarm.keyPair.publicKey, 'hex'))
  t.is(swarm.relayThrough(false), null)
  t.alike(swarm.relayThrough(true), [relay])
  await engine.command({ c: 'network', relays: [] })
  t.is(swarm.relayThrough(true), null)
  await t.exception(engine.command({ c: 'dial', addr: '10.1.2.3' }))
})

test('testnet ordered 64 KiB packets, credit pressure, voice and reconnect', async t => {
  const { a, b } = await pair(t, true)
  t.is(a.link.session.route, 'direct')
  t.is(a.link.session.conn.isInitiator, !b.link.session.conn.isInitiator)
  t.is(a.events.find(e => e.e === 'link.open').check, b.events.find(e => e.e === 'link.open').check)
  t.alike(a.replicas, [b.net.key])
  t.alike(b.replicas, [a.net.key])
  const outstanding = () => a.packets.filter(p => p.kind === 3).reduce((n, p) => n + p.data, 0)
  const delivered = () => b.packets.filter(p => p.kind === 1)
  let sent = 0
  let consumed = 0
  const size = 65536
  function fill() {
    while (sent < 24 && sent * size + size <= WINDOW + outstanding()) {
      a.send(1, b4a.alloc(size, sent++))
    }
  }
  fill()
  await until(() => fill() || delivered().length === 16 && outstanding() === FULL, 'window exhausted')
  fill()
  await delay(100)
  t.is(delivered().length, 16)
  t.is(outstanding(), FULL)
  const frame = b4a.alloc(1100, 1)
  let datagram = null
  b.link.session.conn.once('message', data => { datagram = data })
  a.send(2, frame)
  await until(() => b.packets.some(p => p.kind === 2), 'encrypted datagram')
  t.ok(datagram)
  t.alike(b.packets.find(p => p.kind === 2).data, frame)
  const conn = a.link.session.conn
  conn.trySend(datagram)
  conn.trySend(datagram.subarray(0, 9))
  conn.trySend(b4a.concat([datagram, b4a.from([1])]))
  a.send(2, b4a.from([1, 5]))
  await until(() => b.packets.some(p => p.kind === 2 && p.data.length === 2), 'next voice frame')
  t.is(b.packets.filter(p => p.kind === 2).length, 2)
  while (consumed < 24) {
    await until(() => {
      fill()
      return delivered().length > consumed
    }, 'next ordered packet')
    for (const pkt of delivered().slice(consumed)) {
      t.ok(b4a.equals(pkt.data, b4a.alloc(size, consumed++)))
      b.send(3, size)
    }
  }
  await until(() => outstanding() === sent * size, 'final drain')
  const first = a.link.id
  a.link.session.conn.destroy()
  await until(() => a.link && b.link && a.link.id !== first, 'swarm redial', 20000)
  t.ok(a.events.some(e => e.e === 'link.close' && e.link === first))
  b.send(1, b4a.from('resumed'))
  await until(() => a.packets.some(p => p.kind === 1), 'reconnected packet')
  t.is(b4a.toString(a.packets.find(p => p.kind === 1).data), 'resumed')
})

test('LAN filters require a private on-link address and a matching local interface', t => {
  const nic = { address: '192.168.1.5', netmask: '255.255.255.0' }
  const nets = networks({ Ethernet: [nic], WireGuard: [{ ...nic, address: '10.0.0.2' }] })
  t.is(nets.length, 1)
  t.ok(accepts(nets, '192.168.1.6', nic.address))
  t.absent(accepts(nets, '192.168.1.6', '192.168.2.5'))
  for (const ip of ['192.168.1.0', '192.168.1.5', '192.168.1.255', '192.168.2.1',
    '127.0.0.1', '10.0.0.7', '1.1.1.1', 'localhost', '::1']) t.absent(accepts(nets, ip))
})

test('LAN-only TCP, voice fallback, presence, redial and immediate revocation', async t => {
  const { a, b, members } = await pair(t)
  t.is(a.net.swarm, null)
  t.is(a.link.session.route, 'lan')
  t.is(a.link.session.peer, b.net.key)
  t.exception(() => a.net.lan.dial('8.8.8.8:80'))
  const frame = b4a.from([1, 9, 7])
  b.send(2, frame)
  await until(() => a.packets.length, 'ordered voice')
  t.alike(a.packets[0].data, frame)
  const conn = a.link.session.conn
  b.net.activate(null)
  await until(() => !a.link && !b.link, 'inactive room')
  b.net.activate('home')
  await until(() => a.link && b.link, 'presence resumed')
  t.is(a.link.session.conn, conn)
  conn.destroy()
  await until(() => a.link && b.link && a.link.session.conn !== conn, 'LAN redial')
  members.pop()
  const revoked = a.link.session.conn
  a.net.refresh('home')
  t.ok(revoked.destroying || revoked.destroyed)
  await until(() => !a.link && !b.link, 'removed member')
})

test('blocked IPC drops voice and preserves packets until drain', async t => {
  const { a, b } = await pair(t)
  b.io.busy = true
  a.send(2, b4a.from([1, 3, 5]))
  a.send(1, b4a.from('first'))
  a.send(1, b4a.from('second'))
  await until(() => b.link.incoming === FULL - 11, 'queued packets')
  t.is(b.packets.length, 0)
  b.io.busy = false
  b.io.ondrain()
  t.alike(b.packets.map(p => b4a.toString(p.data)), ['first', 'second'])
  b.send(3, 11)
  await until(() => a.link.remote === FULL, 'credit restored')
  for (let i = 0; i < 17; i++) a.link.channel.messages[0].send(b4a.alloc(65536))
  await until(() => !b.link, 'over-credit peer disconnected')
  t.is(b.packets.length, 18)
})

test('matching UDP beacon upgrades direct to LAN, then falls back without duplicate links', async t => {
  const { bootstrap } = await testnet(3, t)
  const a = peer(t, bootstrap)
  a.net.network({ lan: true })
  await until(() => a.net.lan.timer, 'first bind')
  const port = a.net.lan.port
  const b = peer(t, bootstrap, '127.0.0.2', port)
  b.net.network({ lan: true })
  await until(() => b.net.lan.timer, 'second bind')
  const members = [a.net.key, b.net.key]
  const topic = crypto.randomBytes(32)
  a.join(topic, members)
  await a.net.swarm.flush()
  b.join(topic, members)
  await until(() => a.link && b.link, 'direct')
  t.is(a.link.session.route, 'direct')
  const beacon = b4a.from([...b.net.lan.beacons][0], 'hex')
  b.net.lan.udp.send(beacon, port, '127.0.0.1')
  await until(() => a.link?.session.route === 'lan' && b.link?.session.route === 'lan', 'LAN upgrade')
  t.is(a.net.links.open.size, 1)
  t.is(b.net.links.open.size, 1)
  a.net.network({ lan: false })
  await until(() => a.link?.session.route === 'direct' && b.link?.session.route === 'direct', 'DHT fallback')
  t.is(a.net.links.open.size, 1)
  t.is(b.net.links.open.size, 1)
})

test('knowing a member topic cannot authorize replication or a link', async t => {
  const a = peer(t)
  const b = peer(t)
  const topic = crypto.randomBytes(32)
  const both = [a.net.key, b.net.key]
  a.join(topic, [a.net.key])
  b.join(topic, both, () => false)
  await until(() => a.net.lan.timer && b.net.lan.timer, 'LAN bind')
  a.net.lan.dial('127.0.0.1:' + b.net.lan.port)
  await until(() => !a.net.lan.sockets.size, 'refusal')
  t.is(a.replicas.length + b.replicas.length, 0)
  t.absent([...a.events, ...b.events].some(e => e.e === 'link.open'))
})

test('invalid peer credit, empty and oversized packets close only that connection', async t => {
  for (const [index, data] of [[1, b4a.alloc(2)], [1, b4a.alloc(4, 1)],
    [0, b4a.alloc(0)], [0, b4a.alloc(65537)]]) {
    const { a, b } = await pair(t)
    a.link.channel.messages[index].send(data)
    await until(() => !b.link, 'invalid peer frame rejected')
    t.is(b.packets.length, 0)
    await Promise.all([a.net.close(), b.net.close()])
  }
})
