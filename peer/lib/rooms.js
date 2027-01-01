const Autobase = require('autobase')
const Writer = require('autobase/lib/writer')
const Corestore = require('corestore')
const Hyperbee = require('hyperbee')
const Hypercore = require('hypercore')
const b4a = require('b4a')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')
const crypto = require('hypercore-crypto')
const { hex, bytes, key, binding, deviceBinding, renewBinding, person, messageId, channelId, decide } = require('./rules')
const { hash } = require('./proof')

// A candidate needs its writer before receiving the encryption key. Use the
// bootstrap key as the signature context, including after an invite rotation.
function writer(net, context, owner = false, logs = net.logs[context] || []) {
  // The last one counts after a restore.
  const label = owner ? 'sandio/owner/v1' : logs.length ? 'sandio/local/v1/' + logs[logs.length - 1] : 'sandio/local/v1'
  const seed = hash(net.keyPair.secretKey, label, bytes(context))
  const pair = crypto.keyPair(seed)
  seed.fill(0)
  return { pair, id: hex(Hypercore.key(pair.publicKey, { version: 1 })) }
}

function sign(net, context, id = writer(net, context).id) {
  return { writer: id, sig: hex(crypto.sign(binding(context, id), net.keyPair.secretKey)) }
}

function signDevice(net, context, owner) {
  const { id } = writer(net, context)
  return { writer: id, sig: hex(crypto.sign(deviceBinding(context, id, owner), net.keyPair.secretKey)) }
}

// A member can sign an entry that Autobase refuses with an assertion, which would end
// this process on every start. Ignore the rest of that feed instead, as Autobase
// already does for entries it cannot decode.
const { update } = Writer.prototype
Writer.prototype.update = async function (boot) {
  try {
    return await update.call(this, boot)
  } catch (err) {
    if (this.core.writable || this.base.closing) throw err
    this.frozen = true
    return false
  }
}

function renew(net, context) {
  const { id } = writer(net, context)
  return { writer: id, sig: hex(crypto.sign(renewBinding(context, id), net.keyPair.secretKey)) }
}

async function read(view, k) {
  return (await view.get(k))?.value
}

// The folders above an item, from the inside out. Null when one of them is not there.
async function trail(view, vault, parent) {
  const list = []
  while (parent != null) {
    if (!messageId(parent) || list.length >= 32 || list.includes(parent)) return null
    const path = await read(view, 'item!' + parent)
    const item = typeof path === 'string' ? await read(view, path) : null
    if (item?.kind !== 'folder' || item.vault !== vault) return null
    list.push(parent)
    parent = item.parent
  }
  return list
}

async function empty(view, vault, folder) {
  const prefix = 'file!' + vault + '!' + folder
  for await (const _ of view.createReadStream({ gte: prefix + '!', lt: prefix + '"', limit: 1 })) return false
  return true
}

async function plan(view, op, context, writer, length) {
  if (!op || typeof op.t !== 'string') return
  const state = { context, writer, length, meta: await read(view, 'meta'), seq: view.version }
  if (op.t === 'member.add' || op.t === 'member.unban' || op.t === 'member.writer' || op.t === 'device.add') {
    if (key(op.key)) state.banned = await read(view, 'ban!' + op.key)
    if (key(op.writer)) state.bound = await read(view, 'writer!' + op.writer)
  } else if (op.t === 'channel.add' && channelId(op.id)) {
    state.used = await read(view, 'channel!' + op.id)
  } else if (messageId(op.id) && op.t.startsWith('vault.')) {
    state.location = await read(view, 'item!' + op.id)
    if (typeof state.location === 'string') state.previous = await read(view, state.location)
    const vault = state.previous?.vault ?? op.vault
    if (!channelId(vault)) return
    state.count = await read(view, 'vault!' + vault)
    if (op.t === 'vault.remove') state.empty = await empty(view, vault, op.id)
    else state.trail = await trail(view, vault, op.parent)
  } else if (messageId(op.id)) {
    state.location = await read(view, 'id!' + op.id)
    if (state.location && op.t !== 'msg') state.previous = await read(view, state.location)
  }
  return decide(op, state)
}

async function apply(nodes, view, host) {
  for (const node of nodes) {
    const result = await plan(view, node.value, hex(host.key), hex(node.from.key), node.length)
    if (!result) continue
    const demoted = result.remove || (result.indexer === false ? [result.writer] : [])
    for (const id of demoted) {
      // Autobase 7.28 leaves a zero-length indexer pending after demotion.
      // Its first append would otherwise restore indexing privileges.
      const pending = host.system.pendingIndexers
      const i = pending.findIndex(k => hex(k) === id)
      if (i !== -1) pending.splice(i, 1)
    }
    if (result.writer) await host.addWriter(bytes(result.writer), { indexer: result.indexer })
    for (const id of result.remove || []) await host.removeWriter(bytes(id))
    for (const [k, value] of result.changes) {
      if (value === null) await view.del(k)
      else await view.put(k, value)
    }
  }
}

// logs: of the copy that the backup was made from, to write in its log once more.
async function open(room, bootstrap, enc, createName, logs = room.app.net.logs[bootstrap] || []) {
  const { net, home } = room.app
  const owner = writer(net, enc, true)
  const local = !bootstrap || (bootstrap === owner.id && !logs.length) ? owner : writer(net, bootstrap, false, logs)
  const context = bootstrap || owner.id
  // Corestore namespaces share a replicator. A separate database confines
  // discovery-key requests to the community authorized on this connection.
  const dir = hex(crypto.hash([net.keyPair.publicKey, bytes(context), bytes(enc)])).slice(0, 32)
  room.dir = dir
  const store = new Corestore(path.join(home, 'communities', dir))
  const base = new Autobase(store, bootstrap ? bytes(bootstrap) : null, {
    keyPair: local.pair, encryptionKey: bytes(enc), encrypted: true,
    valueEncoding: 'json', fastForward: false, ackInterval: 1000,
    open: store => new Hyperbee(store.get('community'), {
      keyEncoding: 'utf-8', valueEncoding: 'json', extension: false
    }),
    close: view => view.close(),
    apply,
    async update(view) {
      if (room.base === base && !room.closed) {
        const meta = await read(view, 'meta')
        // A voluntary departure's signed block only exists after the local
        // flush. Send it before closing its writer. Revocations never wait.
        if (room.leaving && meta?.left === net.key && !person(meta, net.key)) {
          room.departure = meta
        } else room.refresh(meta)
      }
    }
  })
  base.on('error', () => room.failure(base))
  try {
    await base.ready()
    await base.update()
    if (hex(base.encryptionKey) !== enc || hex(base.local.key) !== local.id || hex(base.key) !== context) {
      throw new Error('Community key mismatch')
    }
    if (createName) {
      await base.append({ t: 'init', name: createName, owner: net.key,
        ownerName: room.app.name, ...sign(net, context, local.id) })
    }
    return base
  } catch (err) {
    await base.close()
    throw err
  }
}

async function append(base, op) {
  if (!base?.writable) throw new Error('Room is not writable')
  const result = await plan(base.view, op, hex(base.key), hex(base.local.key), base.local.length + 1)
  if (!result) throw new Error('Invalid or unauthorized operation')
  if (!result.duplicate) await base.append(op)
}

async function bans(view) {
  // Leave space in the 1 MiB room event for all members and channels.
  // Authorization always checks ban! directly, even beyond the event limit.
  const list = []
  for await (const { key, value } of view.createReadStream({ gte: 'ban!', lt: 'ban"', limit: 12000 })) {
    if (typeof value !== 'string') list.push(key.slice(4))
  }
  return list
}

async function page(view, channel, before, limit = 50) {
  if (!channelId(channel) || !Number.isSafeInteger(limit) || limit < 1) throw new Error('Invalid history')
  const prefix = 'msg!' + channel + '!'
  let lt = 'msg!' + channel + '"'
  if (before != null) {
    if (!messageId(before)) throw new Error('Invalid cursor')
    lt = await read(view, 'id!' + before)
    if (!lt?.startsWith(prefix)) throw new Error('Unknown cursor')
  }
  const items = []
  let more = false
  let size = 0
  for await (const { value } of view.createReadStream({ gte: prefix, lt, reverse: true })) {
    size += b4a.byteLength(JSON.stringify(value)) + 40
    if (items.length >= Math.min(limit, 500) || size > 960 * 1024) {
      more = true
      break
    }
    items.push(value)
  }
  items.reverse()
  return { items, order: items.map(m => m.id), more }
}

async function tails(room, view, channels) {
  const { net } = room.app
  for (const { id, kind } of channels) {
    if (kind !== 'text' || room.closed || (net.active !== room.id && net.viewed !== room.id)) continue
    const { items, order, more } = await page(view, id)
    const prev = room.tails.get(id)
    const next = new Map(items.map(m => [m.id, JSON.stringify(m)]))
    const changed = items.filter(m => prev?.items.get(m.id) !== next.get(m.id))
    const ids = order.join()
    if (changed.length || prev?.ids !== ids || prev.more !== more) {
      room.tails.set(id, { items: next, ids, more })
      room.emit({ e: 'messages', channel: id, order, items: changed, more })
    }
  }
}

module.exports = { hash, sign, signDevice, renew, read, open, append, bans, page, tails, trail }
