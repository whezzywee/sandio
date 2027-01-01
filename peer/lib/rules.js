const b4a = require('b4a')
const crypto = require('hypercore-crypto')

const hex = data => b4a.toString(data, 'hex')
const bytes = str => b4a.from(str, 'hex')
const key = str => typeof str === 'string' && /^[0-9a-f]{64}$/.test(str)
const secret = str => typeof str === 'string' && /^[0-9a-f]{20}$/.test(str)
const messageId = str => typeof str === 'string' && /^[0-9a-f]{32}$/.test(str)
const channelId = str => typeof str === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(str)
const rank = role => ['member', 'moderator', 'admin', 'owner'].indexOf(role)
const indexer = role => rank(role) >= 2
// The most a vault can hold, the largest file in it, and the largest preview of a file.
const VAULT = 50000
const FILE = 128 * 1024 ** 3
const THUMB = 64 * 1024
const unsafe = /[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069\ud800-\udfff]/u
const name = s => typeof s === 'string' && s.length <= 64 && !!s.trim() &&
  !unsafe.test(s) && [...s].length <= 32

function binding(context, writer) {
  return b4a.concat([b4a.from('sandio/writer/v1'), bytes(context), bytes(writer)])
}

// A device also signs whose device it is, so nobody can attach it to themselves.
function deviceBinding(context, writer, owner) {
  return b4a.concat([b4a.from('sandio/device/v1'), bytes(context), bytes(writer), bytes(owner)])
}

// After a restore: a new log for the same person, signed with their own key.
function renewBinding(context, writer) {
  return b4a.concat([b4a.from('sandio/renew/v1'), bytes(context), bytes(writer)])
}

function renewed(context, identity, writer, sig) {
  return key(identity) && key(writer) && typeof sig === 'string' && /^[0-9a-f]{128}$/.test(sig) &&
    crypto.verify(renewBinding(context, writer), bytes(sig), bytes(identity))
}

function signed(context, identity, writer, sig, owner) {
  return key(identity) && key(writer) && typeof sig === 'string' && /^[0-9a-f]{128}$/.test(sig) &&
    crypto.verify(owner ? deviceBinding(context, writer, owner) : binding(context, writer),
      bytes(sig), bytes(identity))
}

// Everything a person can write from: their PC first, then their linked devices.
const devices = member => [member, ...(member.devices || [])]
const person = (meta, id) => meta?.members.find(m => devices(m).some(d => d.key === id))
const writerOf = (meta, id) => devices(person(meta, id)).find(d => d.key === id).writer

function validMedia(m) {
  if (!m || typeof m !== 'object' || Array.isArray(m) ||
      Object.keys(m).some(k => !['id', 'name', 'size', 'poster'].includes(k))) return false
  if (typeof m.name !== 'string' || b4a.byteLength(m.name) > 210 || unsafe.test(m.name) ||
      /[\\/:*?"<>|]/.test(m.name) || !/^.+\.(png|jpe?g|webp|gif|mp4|m4v|mov)$/i.test(m.name)) return false
  const stem = m.name.split('.')[0].trim()
  return !!stem && !/^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/i.test(stem) &&
    ((Number.isSafeInteger(m.id) && m.id >= 0) ||
      (typeof m.id === 'string' && /^[0-9]{1,20}$/.test(m.id) && BigInt(m.id) < 1n << 64n)) &&
    Number.isSafeInteger(m.size) && m.size > 0 && typeof m.poster === 'string' &&
    m.poster.length <= 20000 && /^[A-Za-z0-9+/]*={0,2}$/.test(m.poster)
}

// Any kind of file, with a name that every system can save.
function fileName(s) {
  if (typeof s !== 'string' || s !== s.trim() || !s || s.endsWith('.') || b4a.byteLength(s) > 210 ||
      unsafe.test(s) || /[\\/:*?"<>|]/.test(s)) return false
  return !/^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/i.test(s.split('.')[0].trim())
}

function body(op) {
  return typeof op.body === 'string' && b4a.byteLength(op.body) <= 8192 &&
    !/[\u0000\ud800-\udfff]/u.test(op.body) && Number.isSafeInteger(op.ts) && op.ts >= 0
}

function memberChange(meta, member, remove = false) {
  const members = meta.members.filter(m => m.key !== member.key)
  if (!remove) members.push(member)
  // Keep the writer binding reserved after removal. Never assign old nodes to a different identity.
  const changes = [['meta', { ...meta, members }], ['member!' + member.key, remove ? null : member]]
  if (!remove) changes.push(['writer!' + member.writer, member.key])
  return changes
}

function init(op, context, writer, length) {
  if (op.t !== 'init' || length !== 1 || context !== writer || op.writer !== writer ||
      !name(op.name) || !name(op.ownerName) || !signed(context, op.owner, writer, op.sig)) return
  const channels = [
    { id: 'general', name: 'General', kind: 'text', locked: false },
    { id: 'voice', name: 'Voice', kind: 'voice', locked: false }
  ]
  const meta = { name: op.name, members: [], channels, invite: null }
  const owner = { key: op.owner, name: op.ownerName, role: 'owner', writer }
  return { changes: [...memberChange(meta, owner), ...channels.map(ch => ['channel!' + ch.id, ch])] }
}

function channel(meta, op, used) {
  if (!channelId(op.id)) return
  const prev = meta.channels.find(c => c.id === op.id)
  let next = null
  if (op.t === 'channel.remove') {
    if (!prev || !meta.channels.some(c => c.id !== op.id && c.kind === 'text')) return
  } else {
    if (!name(op.name) || typeof op.locked !== 'boolean') return
    if (op.t === 'channel.add') {
      if (used || meta.channels.length >= 50 || !['text', 'voice', 'vault'].includes(op.kind)) return
    } else if (!prev) return
    next = { id: op.id, name: op.name, kind: prev ? prev.kind : op.kind, locked: op.locked }
  }
  const channels = prev
    ? meta.channels.map(c => c === prev ? next : c).filter(Boolean)
    : [...meta.channels, next]
  // An id with history must not be recycled into a different channel.
  return { changes: [['meta', { ...meta, channels }], ['channel!' + op.id, next || { removed: true }]] }
}

function message(meta, me, op, { location, previous, seq }) {
  if (!messageId(op.id)) return
  if (op.t === 'msg') {
    if (location) return { duplicate: true, changes: [] }
    const ch = meta.channels.find(c => c.id === op.channel)
    if (ch?.kind !== 'text' || (ch.locked && rank(me.role) < 1) || !body(op) ||
        (!op.body.trim() && !op.media) || (op.media != null && !validMedia(op.media)) ||
        (op.reply != null && !messageId(op.reply))) return
    const item = { id: op.id, author: me.key, name: me.name, body: op.body,
      ts: op.ts, edited: false, deleted: false }
    if (op.media) item.media = op.media
    if (op.reply) item.reply = op.reply
    const path = 'msg!' + ch.id + '!' + seq.toString(16).padStart(16, '0')
    return { changes: [[path, item], ['id!' + op.id, path]] }
  }
  if (!previous || previous.deleted) return
  const own = me.key === previous.author
  if (op.t === 'msg.edit') {
    if (!own || !body(op) || (!op.body.trim() && !previous.media)) return
    return { changes: [[location, { ...previous, body: op.body, edited: true }]] }
  }
  const author = meta.members.find(m => m.key === previous.author)
  if (!own && (rank(me.role) < 1 || rank(me.role) <= rank(author?.role))) return
  const { media, reply, ...item } = previous
  return { changes: [[location, { ...item, body: '', deleted: true }]] }
}

// Sorted by folders first and then by name, so that a page of a huge folder is one short read.
// Only plain letters change case: every device must compute exactly the same path.
function shelf({ vault, parent, kind, name, id }) {
  const plain = name.replace(/[A-Z]/g, c => c.toLowerCase())
  return ['file', vault, parent || 'root', kind === 'folder' ? 0 : 1, plain, id].join('!')
}

function vault(meta, me, op, { location, previous, count, trail, empty }) {
  if (!messageId(op.id)) return
  const ch = meta.channels.find(c => c.id === (op.t === 'vault.add' ? op.vault : previous?.vault))
  if (ch?.kind !== 'vault' || (ch.locked && rank(me.role) < 1)) return
  const total = { items: count?.items ?? 0, size: count?.size ?? 0, rev: (count?.rev ?? 0) + 1 }
  if (op.t === 'vault.remove') {
    const author = meta.members.find(m => m.key === previous.author)
    if (me.key !== previous.author && (rank(me.role) < 1 || rank(me.role) <= rank(author?.role))) return
    if (previous.kind === 'folder' && !empty) return
    total.items--
    total.size -= previous.size ?? 0
    const changes = [[location, null], ['item!' + op.id, { removed: true }], ['vault!' + ch.id, total]]
    for (const hash of [previous.hash, previous.thumb]) {
      if (hash) changes.push(['hash!' + hash + '!' + op.id, null])
    }
    return { changes }
  }
  const parent = op.parent ?? null
  if (!fileName(op.name) || !trail || trail.includes(op.id)) return
  if (op.t === 'vault.edit') {
    const item = { ...previous, name: op.name, parent }
    const path = shelf(item)
    if (path === location && item.name === previous.name) return { duplicate: true, changes: [] }
    return { changes: [[location, null], [path, item], ['item!' + op.id, path], ['vault!' + ch.id, total]] }
  }
  if (location) return { duplicate: true, changes: [] }
  if (total.items >= VAULT || !Number.isSafeInteger(op.ts) || op.ts < 0) return
  const item = { id: op.id, vault: ch.id, parent, kind: op.kind, name: op.name, author: me.key, by: me.name, ts: op.ts }
  const changes = []
  if (op.kind === 'file') {
    if (!key(op.hash) || !Number.isSafeInteger(op.size) || op.size < 1 || op.size > FILE ||
        (op.thumb != null && (!key(op.thumb) || !Number.isSafeInteger(op.thumbSize) || op.thumbSize < 1 ||
          op.thumbSize > THUMB))) return
    Object.assign(item, { size: op.size, hash: op.hash })
    if (op.thumb) Object.assign(item, { thumb: op.thumb, thumbSize: op.thumbSize })
    total.size += op.size
    for (const hash of [item.hash, item.thumb]) {
      if (hash) changes.push(['hash!' + hash + '!' + op.id, ch.id])
    }
  } else if (op.kind !== 'folder') return
  total.items++
  const path = shelf(item)
  return { changes: [...changes, [path, item], ['item!' + op.id, path], ['vault!' + ch.id, total]] }
}

// The command preflight and the replicated log use exactly the same decision.
function decide(op, state) {
  if (!op || typeof op !== 'object' || Array.isArray(op) || 'author' in op) return
  const { meta, context, writer, length, banned, bound, used } = state
  if (!meta) return init(op, context, writer, length)
  const me = meta.members.find(m => devices(m).some(d => d.writer === writer))
  if (!me) return
  const main = me.writer === writer
  const level = rank(me.role)
  const target = meta.members.find(m => m.key === op.key)
  switch (op.t) {
    case 'member.add': {
      if (level < 1 || person(meta, op.key) || banned || meta.members.length >= 256 || !name(op.name) ||
          (bound && bound !== op.key) || !signed(context, op.key, op.writer, op.sig)) return
      const member = { key: op.key, name: op.name, role: 'member', writer: op.writer }
      return { changes: memberChange(meta, member), writer: member.writer, indexer: false }
    }
    case 'member.role': {
      const role = rank(op.role)
      if (role === 3 && level === 3 && target && target !== me) {
        // Exactly one owner at every point of the log: both roles change in one step.
        const handed = { ...target, role: 'owner' }
        const [[, meta1], ...first] = memberChange(meta, handed)
        const changes = [...first, ...memberChange(meta1, { ...me, role: 'admin' })]
        return indexer(target.role) ? { changes } : { changes, writer: target.writer, indexer: true }
      }
      if (!target || role < 0 || role >= 3 || level < 2 || rank(target.role) >= level || role >= level) return
      const changes = memberChange(meta, { ...target, role: op.role })
      if (indexer(target.role) === indexer(op.role)) return { changes }
      return { changes, writer: target.writer, indexer: indexer(op.role) }
    }
    case 'member.remove':
    case 'member.leave': {
      const leave = op.t === 'member.leave'
      if (leave ? level === 3 || !main : !target || level < 1 || level <= rank(target.role) ||
          typeof op.ban !== 'boolean') return
      const member = leave ? me : target
      const changes = memberChange({ ...meta, left: leave ? me.key : null }, member, true)
      if (!leave && op.ban) {
        // A device's ban names its person, so that both are lifted together.
        const linked = devices(member).slice(1).map(d => d.key)
        changes.push(['ban!' + member.key, { devices: linked }], ...linked.map(k => ['ban!' + k, member.key]))
      }
      return { changes, remove: [...devices(member).map(d => d.writer), ...(member.past || [])] }
    }
    case 'member.unban':
      if (level < 1 || !key(op.key) || !banned || typeof banned === 'string') return
      return { changes: [op.key, ...(banned.devices || [])].map(k => ['ban!' + k, null]) }
    // Anyone can pass it on, but only the person can sign it. What the old log still says counts for nothing.
    case 'member.writer': {
      if (!target || bound || !renewed(context, op.key, op.writer, op.sig)) return
      const past = [...(target.past || []), target.writer]
      if (past.length > 16) return
      return { changes: memberChange(meta, { ...target, writer: op.writer, past }), writer: op.writer,
        indexer: indexer(target.role) }
    }
    case 'device.add': {
      const list = me.devices || []
      if (!main || list.length >= 4 || person(meta, op.key) || banned || !name(op.name) ||
          (bound && bound !== op.key) || !signed(context, op.key, op.writer, op.sig, me.key)) return
      const device = { key: op.key, name: op.name, writer: op.writer }
      const changes = memberChange(meta, { ...me, devices: [...list, device] })
      return { changes: [...changes, ['writer!' + op.writer, op.key]], writer: op.writer, indexer: false }
    }
    case 'device.remove': {
      const device = me.devices?.find(d => d.key === op.key)
      if (!device || (!main && device.writer !== writer)) return
      const left = main ? null : device.key
      const changes = memberChange({ ...meta, left }, { ...me, devices: me.devices.filter(d => d !== device) })
      return { changes, remove: [device.writer] }
    }
    case 'member.name':
      if (name(op.name)) return { changes: memberChange(meta, { ...me, name: op.name }) }
      return
    case 'room.name':
      if (level >= 2 && name(op.name)) return { changes: [['meta', { ...meta, name: op.name }]] }
      return
    case 'room.invite':
      if (level >= 2 && secret(op.invite)) return { changes: [['meta', { ...meta, invite: op.invite }]] }
      return
    case 'channel.add':
    case 'channel.edit':
    case 'channel.remove':
      if (level >= 2) return channel(meta, op, used)
      return
    case 'msg':
    case 'msg.edit':
    case 'msg.delete':
      return message(meta, me, op, state)
    case 'vault.add':
    case 'vault.edit':
    case 'vault.remove':
      return vault(meta, me, op, state)
  }
}

module.exports = { hex, bytes, name, unsafe, key, secret, messageId, channelId, rank, binding, deviceBinding, renewBinding, signed,
  devices, person, writerOf, fileName, FILE, THUMB, decide }
