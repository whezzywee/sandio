const Engine = require('./lib/engine')
const createCommunity = require('./lib/community')
const { Decoder, Output } = require('./lib/ipc')

const Pipe = globalThis.Bare && require('bare-pipe')
const input = Pipe ? new Pipe(0) : process.stdin
const output = Pipe ? new Pipe(1) : process.stdout
// A pending read on a two-way pipe would block writes to it.
if (Pipe) output.push(null)
const io = new Output(output)
const engine = new Engine(io, createCommunity)
let closing = false
let pending = Promise.resolve()
let queued = 0

function stop() {
  if (closing) return
  closing = true
  input.destroy()
  pending.finally(() => engine.close()).catch(() => {}).finally(() => io.end())
}

async function command(cmd) {
  const { n, c } = cmd
  if (c === 'quit') {
    io.event({ e: 'reply', n, ok: true })
    return stop()
  }
  try {
    const result = await engine.command(cmd)
    io.event({ ...result, e: 'reply', n, ok: true })
  } catch (err) {
    io.event({ e: 'reply', n, ok: false, error: err.message || 'Command failed' })
  }
}

const decoder = new Decoder((kind, link, data) => {
  // Packets and credit must never wait for a slow command.
  if (kind !== 0) return engine.net?.links.receive(kind, link, data)
  if (!Number.isSafeInteger(data.n) || data.n < 0 || typeof data.c !== 'string') {
    throw new Error('Invalid command')
  }
  if (queued >= 1024) throw new Error('Too many commands')
  // Reading a file may wait for someone else. Nothing in the app waits with it.
  if ((engine.community && /^vault\.(read|thumb|list|find|who)$/.test(data.c)) || data.c.startsWith('backup.')) {
    queued++
    return void command(data).catch(stop).finally(() => queued--)
  }
  queued++
  pending = pending.then(() => {
    queued--
    if (!closing) return command(data)
  }).catch(stop)
})

input.on('data', chunk => {
  if (closing) return
  try {
    decoder.push(chunk)
  } catch {
    stop()
  }
})
input.on('end', stop)
input.on('close', stop)
input.on('error', stop)
output.on('error', stop)
output.on('close', stop)
