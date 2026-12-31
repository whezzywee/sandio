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
const unsafe = /[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069\ud800-\udfff]/u
const name = s => typeof s === 'string' && s.length <= 64 && !!s.trim() &&
  !unsafe.test(s) && [...s].length <= 32

function binding(context, writer) {
  return b4a.concat([b4a.from('sandio/writer/v1'), bytes(context), bytes(writer)])
}

function signed(context, identity, writer, sig) {
  return key(identity) && key(writer) && typeof sig === 'string' && /^[0-9a-f]{128}$/.test(sig) &&
    crypto.verify(binding(context, writer), bytes(sig), bytes(identity))
}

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
      if (used || meta.channels.length >= 50 || !['text', 'voice'].includes(op.kind)) return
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
    return { changes: [[location, { ...previous, body: op.body, ts: op.ts, edited: true }]] }
  }
  const author = meta.members.find(m => m.key === previous.author)
  if (!own && (rank(me.role) < 1 || rank(me.role) <= rank(author?.role))) return
  const { media, reply, ...item } = previous
  return { changes: [[location, { ...item, body: '', deleted: true }]] }
}

// The command preflight and the replicated log use exactly the same decision.
function decide(op, state) {
  if (!op || typeof op !== 'object' || Array.isArray(op) || 'author' in op) return
  const { meta, context, writer, length, banned, bound, used } = state
  if (!meta) return init(op, context, writer, length)
  const me = meta.members.find(m => m.writer === writer)
  if (!me) return
  const level = rank(me.role)
  const target = meta.members.find(m => m.key === op.key)
  switch (op.t) {
    case 'member.add': {
      if (level < 1 || target || banned || meta.members.length >= 256 || !name(op.name) ||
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
      if (leave ? level === 3 : !target || level < 1 || level <= rank(target.role) ||
          typeof op.ban !== 'boolean') return
      const member = leave ? me : target
      const changes = memberChange({ ...meta, left: leave ? me.key : null }, member, true)
      if (!leave && op.ban) changes.push(['ban!' + member.key, true])
      return { changes, remove: member.writer }
    }
    case 'member.unban':
      if (level >= 1 && key(op.key) && banned) return { changes: [['ban!' + op.key, null]] }
      return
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
  }
}

module.exports = { hex, bytes, name, key, secret, messageId, channelId, rank, binding, signed, decide }
