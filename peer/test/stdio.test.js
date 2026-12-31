const test = require('brittle')
const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { Decoder, encode } = require('../lib/ipc')

// Starts the real process, so it needs Node's child_process. The engine itself still runs on Bare.
const skip = !!globalThis.Bare

function start(t, stdio) {
  const { spawn } = process.getBuiltinModule('child_process')
  const { join } = process.getBuiltinModule('path')
  const child = spawn(require('bare-runtime')(), [join(__dirname, '..', 'index.js')], {
    stdio: [stdio, stdio, 'inherit'], windowsHide: true
  })
  t.teardown(() => child.kill())
  const events = []
  const decoder = new Decoder((kind, link, data) => events.push(data))
  child.stdout.on('data', chunk => decoder.push(chunk))
  const closed = new Promise(resolve => child.once('close', resolve))
  const seed = crypto.randomBytes(32)
  const key = b4a.toString(crypto.keyPair(seed).publicKey, 'hex')
  const send = cmd => child.stdin.write(encode(0, 0, cmd))
  send({ n: 1, c: 'init', v: 1, seed: b4a.toString(seed, 'hex'), rooms: [], active: null, lan: false, bootstrap: [] })
  return { child, events, closed, key, send, decoder }
}

// Rust gives the child ordinary synchronous pipes. That is Node's 'pipe', not 'overlapped'.
for (const stdio of ['pipe', 'overlapped']) {
  test('every reply arrives over ' + stdio, { skip, timeout: 15000 }, async t => {
    const p = start(t, stdio)
    for (let n = 2; n < 200; n++) p.send({ n, c: 'nonsense' })
    p.send({ n: 200, c: 'quit' })
    t.is(await p.closed, 0)
    p.decoder.end()
    t.is(p.events.find(e => e.e === 'ready').key, p.key)
    const replies = p.events.filter(e => e.e === 'reply')
    t.alike(replies.map(e => e.n), Array.from({ length: 200 }, (_, i) => i + 1))
    t.ok(replies[0].ok && replies[199].ok && !replies[1].ok)
  })

  test('closed or corrupt stdin ends the engine over ' + stdio, { skip, timeout: 15000 }, async t => {
    const eof = start(t, stdio)
    eof.child.stdin.end()
    t.is(await eof.closed, 0)
    const bad = start(t, stdio)
    bad.child.stdin.write(b4a.from([255, 255, 255, 255]))
    t.is(await bad.closed, 0)
  })
}
