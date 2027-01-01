const b4a = require('b4a')
const sodium = require('sodium-universal')
const Corestore = require('corestore')
const crypto = require('hypercore-crypto')
const { hex, bytes, key } = require('./rules')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

// One encrypted file with an account, its rooms and their chats.
//
//   magic | work (u32) | memory (u32) | salt | stream header | sealed pieces
//
// Argon2id turns the password into the key and XChaCha20-Poly1305 seals the content, both
// from libsodium. Every piece is authenticated in order and the last one is marked, so a
// changed, shuffled or cut file is refused. Nothing in the file is readable without the
// password, and nobody can reset it.
const MAGIC = b4a.from('SANDIO-BACKUP-1\n')
const WORK = 4
const MEMORY = 128 * 1024 * 1024
const PIECE = 64 * 1024
const EXTRA = sodium.crypto_secretstream_xchacha20poly1305_ABYTES
const HEAD = MAGIC.length + 8 + sodium.crypto_pwhash_SALTBYTES + sodium.crypto_secretstream_xchacha20poly1305_HEADERBYTES
const WRONG = 'Wrong password, or this file is damaged'
const FOLDERS = ['communities', 'looks', 'emojis', 'extras']
// The store writes CORESTORE again. It ties a folder to one disk, so that no log is ever
// continued from two places. A restored account starts a new log instead.
const SKIP = ['LOCK', 'CORESTORE']
const breathe = () => new Promise(resolve => setImmediate(resolve))

async function derive(password, salt, work, memory) {
  const secret = b4a.from(password.normalize('NFC'))
  const out = b4a.alloc(sodium.crypto_secretstream_xchacha20poly1305_KEYBYTES)
  try {
    if (sodium.crypto_pwhash_async) {
      await sodium.crypto_pwhash_async(out, secret, salt, work, memory, sodium.crypto_pwhash_ALG_ARGON2ID13)
    } else sodium.crypto_pwhash(out, secret, salt, work, memory, sodium.crypto_pwhash_ALG_ARGON2ID13)
  } finally {
    secret.fill(0)
  }
  return out
}

function check(password) {
  if (typeof password !== 'string' || [...password].length < 10 || password.length > 1024) {
    throw new Error('Use a password of at least 10 characters')
  }
}

class Seal {
  constructor(file) {
    this.fd = fs.openSync(file, 'w')
    this.state = b4a.alloc(sodium.crypto_secretstream_xchacha20poly1305_STATEBYTES)
    this.held = b4a.alloc(PIECE)
    this.at = 0
  }

  async start(password) {
    const head = b4a.alloc(HEAD)
    head.set(MAGIC)
    const view = new DataView(head.buffer, head.byteOffset)
    view.setUint32(MAGIC.length, WORK, true)
    view.setUint32(MAGIC.length + 4, MEMORY, true)
    const from = MAGIC.length + 8
    const salt = head.subarray(from, from + sodium.crypto_pwhash_SALTBYTES)
    sodium.randombytes_buf(salt)
    const secret = await derive(password, salt, WORK, MEMORY)
    sodium.crypto_secretstream_xchacha20poly1305_init_push(this.state, head.subarray(from + salt.length), secret)
    secret.fill(0)
    this.first = head
    fs.writeSync(this.fd, head)
  }

  piece(last) {
    const out = b4a.alloc(this.at + EXTRA)
    sodium.crypto_secretstream_xchacha20poly1305_push(this.state, out, this.held.subarray(0, this.at), this.first,
      last ? sodium.crypto_secretstream_xchacha20poly1305_TAG_FINAL : sodium.crypto_secretstream_xchacha20poly1305_TAG_MESSAGE)
    this.first = null // Only the first piece vouches for the header.
    fs.writeSync(this.fd, out)
    this.at = 0
  }

  write(data) {
    for (let from = 0; from < data.length;) {
      const n = Math.min(PIECE - this.at, data.length - from)
      this.held.set(data.subarray(from, from + n), this.at)
      this.at += n
      from += n
      if (this.at === PIECE) this.piece(false)
    }
  }

  end() {
    this.piece(true)
    fs.fsyncSync(this.fd)
    this.close()
  }

  close() {
    this.state.fill(0)
    this.held.fill(0)
    if (this.fd !== null) fs.closeSync(this.fd)
    this.fd = null
  }
}

class Unseal {
  constructor(file) {
    this.fd = fs.openSync(file, 'r')
    this.size = fs.fstatSync(this.fd).size
    this.at = 0
    this.plain = b4a.alloc(0)
  }

  take(n) {
    const out = b4a.alloc(Math.min(n, this.size - this.at))
    for (let from = 0; from < out.length;) {
      const got = fs.readSync(this.fd, out, from, out.length - from, this.at)
      if (!got) throw new Error(WRONG)
      from += got
      this.at += got
    }
    return out
  }

  async start(password) {
    const head = this.take(HEAD)
    if (head.length < HEAD || !b4a.equals(head.subarray(0, MAGIC.length), MAGIC)) throw new Error('This isn’t a Sandio backup')
    const view = new DataView(head.buffer, head.byteOffset)
    const work = view.getUint32(MAGIC.length, true)
    const memory = view.getUint32(MAGIC.length + 4, true)
    // A strange file must not take all memory of this device.
    if (work < 1 || work > 16 || memory < 8192 || memory > 512 * 1024 * 1024) throw new Error(WRONG)
    const from = MAGIC.length + 8
    const secret = await derive(password, head.subarray(from, from + sodium.crypto_pwhash_SALTBYTES), work, memory)
    this.state = b4a.alloc(sodium.crypto_secretstream_xchacha20poly1305_STATEBYTES)
    sodium.crypto_secretstream_xchacha20poly1305_init_pull(this.state, head.subarray(from + sodium.crypto_pwhash_SALTBYTES), secret)
    secret.fill(0)
    this.first = head
    this.piece()
  }

  piece() {
    if (this.done) throw new Error(WRONG)
    const sealed = this.take(PIECE + EXTRA)
    if (sealed.length < EXTRA) throw new Error(WRONG)
    const out = b4a.alloc(sealed.length - EXTRA)
    const tag = b4a.alloc(1)
    try {
      const n = sodium.crypto_secretstream_xchacha20poly1305_pull(this.state, out, tag, sealed, this.first)
      if (n === false) throw new Error(WRONG)
    } catch {
      throw new Error(WRONG)
    }
    this.first = null
    this.done = tag[0] === sodium.crypto_secretstream_xchacha20poly1305_TAG_FINAL
    if (this.done !== (this.at === this.size)) throw new Error(WRONG)
    this.plain = out
  }

  // At most n bytes. Empty at the end.
  some(n) {
    while (!this.plain.length && !this.done) this.piece()
    const out = this.plain.subarray(0, n)
    this.plain = this.plain.subarray(out.length)
    return out
  }

  exact(n) {
    const out = b4a.alloc(n)
    for (let from = 0; from < n;) {
      const part = this.some(n - from)
      if (!part.length) throw new Error(WRONG)
      out.set(part, from)
      from += part.length
    }
    return out
  }

  close() {
    this.state?.fill(0)
    fs.closeSync(this.fd)
  }
}

function files(root, folder, list = []) {
  const dir = path.join(root, folder)
  if (!fs.existsSync(dir)) return list
  for (const name of fs.readdirSync(dir)) {
    const at = folder + '/' + name
    const stat = fs.statSync(path.join(root, at))
    if (stat.isDirectory()) files(root, at, list)
    else if (stat.isFile() && !SKIP.includes(name) && !name.endsWith('.part')) list.push({ path: at, size: stat.size })
  }
  return list
}

// Copies the signed logs of everyone in a room, but not the key that writes this device's own.
async function copy(room, dir) {
  const store = new Corestore(dir)
  const from = room.base.store
  const a = from.replicate(true)
  const b = store.replicate(false)
  a.on('error', () => {})
  b.on('error', () => {})
  a.pipe(b).pipe(a)
  const open = []
  const view = room.base.view.snapshot()
  try {
    for await (const { key: id } of view.createReadStream({ gte: 'writer!', lt: 'writer"' })) {
      const k = bytes(id.slice(7))
      const source = from.get({ key: k })
      open.push(source)
      await source.ready()
      const length = source.contiguousLength
      if (!length) continue
      const target = store.get({ key: k })
      open.push(target)
      await target.ready()
      await target.update({ wait: true })
      await target.download({ start: 0, end: length }).done()
      if (target.contiguousLength < length) throw new Error('A chat could not be copied')
    }
  } finally {
    await view.close()
    for (const core of open) await core.close()
    a.destroy()
    b.destroy()
    await store.close()
  }
}

async function create({ file, password, state, extra = {} }, app) {
  check(password)
  if (typeof file !== 'string' || !state || typeof state !== 'object' || !app.home) throw new Error('Invalid backup')
  const temp = path.join(app.home, 'backup')
  const part = file + '.part'
  let seal = null
  fs.rmSync(temp, { recursive: true, force: true })
  try {
    const rooms = [...app.rooms.values()].filter(r => r.me && r.base)
    const ids = new Set(rooms.map(r => r.id))
    for (const room of rooms) await copy(room, path.join(temp, 'communities', room.dir))
    const list = files(temp, 'communities').map(f => ({ ...f, from: path.join(temp, f.path) }))
    for (const folder of ['looks', 'emojis', 'extras']) {
      for (const f of files(app.home, folder)) {
        if (ids.has(f.path.split('/')[1])) list.push({ ...f, from: path.join(app.home, f.path) })
      }
    }
    for (const [name, from] of Object.entries(extra)) {
      if (/^[a-z]{1,20}$/.test(name) && fs.existsSync(from)) list.push({ path: name, size: fs.statSync(from).size, from })
    }
    seal = new Seal(part)
    await seal.start(password)
    const entry = value => {
      const text = b4a.from(JSON.stringify(value))
      const size = b4a.alloc(4)
      new DataView(size.buffer, size.byteOffset).setUint32(0, text.length, true)
      seal.write(size)
      seal.write(text)
      text.fill(0)
    }
    entry({ v: 1, made: Date.now(), rooms: rooms.map(r => r.key), state })
    const buf = b4a.alloc(PIECE * 4)
    for (const { path, size, from } of list) {
      entry({ path, size })
      const fd = fs.openSync(from, 'r')
      try {
        for (let at = 0; at < size;) {
          const n = fs.readSync(fd, buf, 0, Math.min(buf.length, size - at), at)
          if (!n) throw new Error('A file changed during the backup')
          seal.write(buf.subarray(0, n))
          at += n
          await breathe()
        }
      } finally {
        fs.closeSync(fd)
      }
    }
    entry({ end: true })
    seal.end()
    fs.renameSync(part, file)
    return { size: fs.statSync(file).size, rooms: rooms.length }
  } catch (err) {
    fs.rmSync(part, { force: true })
    throw err
  } finally {
    seal?.close()
    fs.rmSync(temp, { recursive: true, force: true })
  }
}

// Into a new folder. The app puts it in place and starts again. Every restored room gets a
// new log for this person: the old one may have grown since, and two copies of it that
// differ would lock them out of the room.
async function open({ file, password, into }) {
  if (typeof file !== 'string' || typeof into !== 'string' || typeof password !== 'string') throw new Error('Invalid backup')
  if (fs.existsSync(into)) throw new Error('Invalid backup')
  const from = new Unseal(file)
  try {
    await from.start(password)
    const entry = (limit = 4096) => {
      const size = from.exact(4)
      const n = new DataView(size.buffer, size.byteOffset).getUint32(0, true)
      if (!n || n > limit) throw new Error(WRONG)
      return JSON.parse(b4a.toString(from.exact(n)))
    }
    const head = entry(4 * 1024 * 1024)
    if (head?.v !== 1) throw new Error('This backup needs a newer version of Sandio')
    if (!Array.isArray(head.rooms) || !head.rooms.every(key) || !head.state) throw new Error(WRONG)
    fs.mkdirSync(into, { recursive: true })
    const step = '[A-Za-z0-9_-][A-Za-z0-9._-]{0,120}'
    const inside = new RegExp(`^(${FOLDERS.join('|')})(/${step}){1,6}$`)
    while (true) {
      const next = entry()
      if (next.end) break
      const { path: at, size } = next
      if (typeof at !== 'string' || !(inside.test(at) || /^[a-z]{1,20}$/.test(at)) ||
          !Number.isSafeInteger(size) || size < 0) throw new Error(WRONG)
      const to = path.join(into, at)
      fs.mkdirSync(path.dirname(to), { recursive: true })
      const fd = fs.openSync(to, 'wx')
      try {
        for (let left = size; left;) {
          const part = from.some(Math.min(left, PIECE * 4))
          if (!part.length) throw new Error(WRONG)
          fs.writeSync(fd, part)
          left -= part.length
          await breathe()
        }
      } finally {
        fs.closeSync(fd)
      }
    }
    if (from.plain.length || !from.done) throw new Error(WRONG)
    const logs = head.state.logs ?? {}
    for (const room of head.rooms) logs[room] = [...(logs[room] ?? []), hex(crypto.randomBytes(16))]
    delete head.state.logs
    fs.writeFileSync(path.join(into, 'logs.json'), JSON.stringify(logs))
    return { state: head.state, made: head.made }
  } catch (err) {
    fs.rmSync(into, { recursive: true, force: true })
    throw err
  } finally {
    from.close()
  }
}

module.exports = { create, open }
