const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const { hex, key, messageId, channelId, devices, rank, fileName, FILE, THUMB } = require('./rules')
const { read, append, trail } = require('./rooms')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const files = globalThis.Bare ? fs : fs.promises
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')
const windows = (globalThis.Bare ? Bare.platform : process.platform) === 'win32'

const protocol = 'sandio/vault/1'
const CHUNK = 32 * 1024
const MAP = -1
const READ = 256 * 1024
const CACHE = 1024 ** 3
const PATIENCE = 12000

// A file travels in pieces that anyone can check, so everyone who has some of it can help send it.
// Large files get larger pieces: the list of their hashes never passes 512 KiB.
function pieceOf(size) {
  let n = 256 * 1024
  while (size / n > 16384) n *= 2
  return n
}

function rootOf(size, map) {
  return hex(crypto.hash([b4a.from(protocol + '!' + size + '!'), map]))
}

const countOf = size => Math.ceil(size / pieceOf(size))
const has = (bits, n) => !!bits && (bits === true || !!(bits[n >> 3] & (1 << (n & 7))))
const mark = (bits, n) => { bits[n >> 3] |= 1 << (n & 7) }

async function handle(file, flags, run) {
  // bare-fs hands out numbers, Node an object.
  const fd = await files.open(file, flags)
  try {
    return await run(fd)
  } finally {
    if (globalThis.Bare) await fs.close(fd)
    else await fd.close()
  }
}

async function readAt(file, at, size) {
  return handle(file, 'r', async fd => {
    const buf = b4a.allocUnsafe(size)
    let got = 0
    while (got < size) {
      const n = globalThis.Bare
        ? await fs.read(fd, buf, got, size - got, at + got)
        : (await fd.read(buf, got, size - got, at + got)).bytesRead
      if (!n) throw new Error('This file changed')
      got += n
    }
    return buf
  })
}

async function writeAt(file, at, data) {
  return handle(file, 'r+', async fd => {
    let put = 0
    while (put < data.length) {
      put += globalThis.Bare
        ? await fs.write(fd, data, put, data.length - put, at + put)
        : (await fd.write(data, put, data.length - put, at + put)).bytesWritten
    }
  })
}

const stampOf = st => Math.floor(st.mtimeMs)

// Pieces of files that people look at without saving them. Shared by all rooms.
class Cache {
  constructor(dir, limit = CACHE) {
    this.dir = dir
    this.limit = limit
    this.size = 0
    this.pieces = new Map()
    fs.rmSync(dir, { recursive: true, force: true })
  }

  file(hash, n) {
    return path.join(this.dir, hash.slice(0, 32) + '-' + n)
  }

  async put(hash, n, data) {
    const id = hash + '/' + n
    if (this.pieces.has(id) || data.length > this.limit / 4) return false
    this.pieces.set(id, data.length)
    this.size += data.length
    await files.mkdir(this.dir, { recursive: true })
    await files.writeFile(this.file(hash, n), data)
    for (const [old, size] of this.pieces) {
      if (this.size <= this.limit) break
      if (old === id) continue
      const [h, i] = old.split('/')
      this.pieces.delete(old)
      this.size -= size
      await files.rm(this.file(h, i), { force: true })
    }
    return true
  }

  async get(hash, n) {
    const id = hash + '/' + n
    const size = this.pieces.get(id)
    if (size === undefined) return null
    // Used again, so it goes last.
    this.pieces.delete(id)
    this.pieces.set(id, size)
    return files.readFile(this.file(hash, n)).catch(() => {
      if (this.pieces.delete(id)) this.size -= size
      return null
    })
  }

  close() {
    fs.rmSync(this.dir, { recursive: true, force: true })
  }
}

// A few pieces leave at a time, first come first served, so that one busy
// file or person cannot keep everyone else waiting.
class Turns {
  constructor(limit) {
    this.free = limit
    this.queue = []
  }

  async take() {
    if (this.free > 0) this.free--
    else await new Promise(resolve => this.queue.push(resolve))
  }

  give() {
    const next = this.queue.shift()
    if (next) next()
    else this.free++
  }
}

// One file on its way to this device, for watching, saving or both.
class Load {
  constructor(vault, { hash, size }) {
    this.vault = vault
    this.hash = hash
    this.size = size
    this.piece = pieceOf(size)
    this.count = countOf(size)
    this.map = null
    this.wants = new Map()
    this.flying = new Map()
    this.ahead = new Set()
    this.bits = b4a.alloc(Math.ceil(this.count / 8))
    this.save = null
  }

  length(n) {
    return n === MAP ? this.count * 32 : Math.min(this.piece, this.size - n * this.piece)
  }

  get idle() {
    return !this.wants.size && !this.flying.size && !this.save
  }

  // Asks for a piece that someone is waiting for.
  want(n) {
    this.last = Date.now()
    return new Promise((resolve, reject) => {
      const entry = this.wants.get(n) || { waiting: [] }
      entry.waiting.push({ resolve, reject, until: Date.now() + PATIENCE })
      this.wants.set(n, entry)
      this.vault.look(this)
    })
  }

  // The pieces to get next, most urgent first.
  * next() {
    if (!this.map) {
      yield MAP
      return
    }
    yield * this.wants.keys()
    yield * this.ahead
    if (!this.save) return
    // Everyone starts at another place, so that people saving the same file can swap pieces.
    for (let i = 0; i < this.count; i++) {
      const n = (this.save.start + i) % this.count
      if (!has(this.save.bits, n)) yield n
    }
  }

  async got(n, data) {
    if (n === MAP) {
      if (rootOf(this.size, data) !== this.hash) return false
      this.map = data
      await this.vault.keepMap(this.hash, data)
      return true
    }
    if (!b4a.equals(crypto.hash(data), this.map.subarray(n * 32, n * 32 + 32))) return false
    this.ahead.delete(n)
    if (this.save && !has(this.save.bits, n)) await this.save.put(n, data)
    else if (!this.save && await this.vault.cache.put(this.hash, n, data)) mark(this.bits, n)
    const entry = this.wants.get(n)
    this.wants.delete(n)
    for (const w of entry?.waiting || []) w.resolve(data)
    this.vault.changed(this.hash)
    return true
  }

  fail(err) {
    for (const [, { waiting }] of this.wants) for (const w of waiting) w.reject(err)
    this.wants.clear()
  }

  // Someone who waits for a picture hears soon that nobody has it. Saving keeps waiting.
  expire(now) {
    for (const [n, entry] of this.wants) {
      if (this.flying.has(n)) continue
      entry.waiting = entry.waiting.filter(w => w.until > now || w.reject(new Error('Nobody who has this file is online')))
      if (!entry.waiting.length) this.wants.delete(n)
    }
  }
}

// A file that someone chose to keep on this device.
class Save {
  constructor(load, item, file) {
    this.load = load
    this.item = item
    this.path = file
    this.part = file + '.part'
    this.bits = b4a.alloc(load.bits.length)
    this.start = Math.floor(Math.random() * load.count)
    this.left = load.count
    this.done = 0
  }

  add(n) {
    mark(this.bits, n)
    this.left--
    this.done += this.load.length(n)
  }

  async put(n, data) {
    if (this.stopped || has(this.bits, n)) return
    try {
      await writeAt(this.part, n * this.load.piece, data)
    } catch (err) {
      return this.load.vault.stop(this.item.id, err.code === 'ENOSPC' ? 'There is no space left for this file' : 'This file cannot be saved there')
    }
    if (has(this.bits, n) || this.stopped) return
    this.add(n)
    this.load.vault.job(this)
    if (!this.left) await this.load.vault.finish(this)
  }
}

class Vault {
  constructor(room) {
    this.room = room
    this.net = room.app.net
    this.cache = room.app.cache
    this.turns = room.app.turns
    this.sessions = new Set()
    this.held = new Map()
    this.loads = new Map()
    this.saves = new Map()
    this.revs = new Map()
    this.shared = new Map()
    this.jobs = Promise.resolve()
    this.adding = new Map()
    this.dir = path.join(room.app.home, 'vaults', room.id)
    try {
      const saved = JSON.parse(fs.readFileSync(path.join(this.dir, 'held.json'), 'utf8'))
      for (const [hash, h] of saved.held) this.held.set(hash, h)
      this.resume = saved.saves || []
    } catch {
      this.resume = []
    }
    this.timer = setInterval(() => this.tick(), 1000)
    this.timer.unref?.()
  }

  get view() {
    return this.room.base.view
  }

  emit(event) {
    if (!this.closed) this.room.emit(event)
  }

  // What this device keeps, written a moment after the last change.
  store() {
    if (this.closed || this.storing) return
    this.storing = setTimeout(() => this.write(), 500)
  }

  write() {
    clearTimeout(this.storing)
    this.storing = null
    const saves = [...this.saves.values()].map(({ item, path }) => ({ id: item.id, path }))
    fs.mkdirSync(this.dir, { recursive: true })
    const file = path.join(this.dir, 'held.json')
    fs.writeFileSync(file + '.part', JSON.stringify({ held: [...this.held], saves: [...saves, ...this.resume] }))
    fs.renameSync(file + '.part', file)
  }

  mapFile(hash) {
    return path.join(this.dir, 'maps', hash)
  }

  async keepMap(hash, map) {
    await files.mkdir(path.join(this.dir, 'maps'), { recursive: true })
    await files.writeFile(this.mapFile(hash), map)
  }

  async mapOf(hash, size) {
    const load = this.loads.get(hash)
    if (load?.map) return load.map
    const map = await files.readFile(this.mapFile(hash)).catch(() => null)
    return map && rootOf(size, map) === hash ? map : null
  }

  // The kept copy, or nothing when its owner moved or changed it since.
  async kept(hash) {
    const h = this.held.get(hash)
    if (!h) return null
    const st = await files.stat(h.path).catch(() => null)
    if (this.held.get(hash) !== h) return null
    if (st?.isFile() && st.size === h.size && stampOf(st) === h.stamp) return h
    this.held.delete(hash)
    this.store()
    this.changed(hash)
    return null
  }

  async hold(hash, file, size) {
    const st = await files.stat(file)
    if (st.size !== size) throw new Error('This file changed')
    this.held.set(hash, { path: file, size, stamp: stampOf(st) })
    this.store()
    this.changed(hash)
  }

  // Only files that are in one of this room's vaults right now may leave this device.
  async allowed(hash) {
    const known = this.shared.get(hash)
    if (known !== undefined) return known
    let found = false
    const prefix = 'hash!' + hash
    for await (const { value } of this.scan({ gte: prefix + '!', lt: prefix + '"' })) {
      if (this.room.meta?.channels.some(c => c.id === value && c.kind === 'vault')) {
        found = true
        break
      }
    }
    if (this.shared.size > 5000) this.shared.clear()
    this.shared.set(hash, found)
    return found
  }

  // What this device can send of a file: true for everything.
  async state(hash) {
    if (!await this.allowed(hash)) return null
    if (await this.kept(hash)) return true
    const load = this.loads.get(hash)
    if (!load?.map) return null
    return load.save ? load.save.bits : load.bits
  }

  async local(hash, n) {
    const h = await this.kept(hash)
    if (h) {
      const piece = pieceOf(h.size)
      return readAt(h.path, n * piece, Math.min(piece, h.size - n * piece))
    }
    const load = this.loads.get(hash)
    if (load?.save && has(load.save.bits, n)) return readAt(load.save.part, n * load.piece, load.length(n))
    const data = await this.cache.get(hash, n)
    if (!data && load && !load.save && has(load.bits, n)) {
      load.bits[n >> 3] &= ~(1 << (n & 7))
      this.changed(hash)
    }
    return data
  }

  // One moment of the log, however long the reading takes.
  async * scan(range) {
    const view = this.view.snapshot()
    try {
      yield * view.createReadStream(range)
    } finally {
      await view.close()
    }
  }

  // Runs after every change of the log.
  async update(view) {
    this.shared.clear()
    for (const { id, kind } of this.room.meta?.channels || []) {
      if (kind !== 'vault') continue
      const total = await read(view, 'vault!' + id)
      const rev = total?.rev ?? 0
      if (this.revs.get(id) === rev) continue
      this.revs.set(id, rev)
      this.emit({ e: 'vault', vault: id, items: total?.items ?? 0, size: total?.size ?? 0 })
    }
    if (!this.resumed) {
      this.resumed = true
      this.wake().catch(() => {})
    }
  }

  // Goes on with files that were being saved, and drops what left the vaults meanwhile.
  async wake() {
    for (const hash of [...this.held.keys()]) {
      if (this.closed) return
      if (!await this.allowed(hash)) await this.drop(hash)
    }
    for (const { id, path: file } of this.resume.splice(0)) {
      const item = await this.item(id).catch(() => null)
      if (item?.kind === 'file' && !this.closed && !this.loads.get(item.hash)?.save) this.save(item, file)
    }
    // Lists of pieces from files that were only looked at.
    for (const hash of await files.readdir(path.join(this.dir, 'maps')).catch(() => [])) {
      if (!this.held.has(hash) && !this.loads.has(hash)) await files.rm(this.mapFile(hash), { force: true })
    }
  }

  // A copy that Sandio made for itself goes too. Anything the person saved stays.
  async drop(hash) {
    const h = this.held.get(hash)
    this.held.delete(hash)
    this.store()
    await files.rm(this.mapFile(hash), { force: true })
    if (h && path.dirname(path.dirname(h.path)) === this.dir) await files.rm(h.path, { force: true })
  }

  async item(id) {
    if (!messageId(id)) throw new Error('Invalid file')
    const at = await read(this.view, 'item!' + id)
    const item = typeof at === 'string' ? await read(this.view, at) : null
    if (!item) throw new Error('This is no longer in the vault')
    return item
  }

  tick() {
    const now = Date.now()
    for (const [hash, load] of this.loads) {
      load.expire(now)
      if (load.idle && now - load.last > 60000) {
        this.seek(load, false)
        this.loads.delete(hash)
      } else if (!load.idle && now - load.last > 2000) this.seek(load, true)
    }
    for (const s of this.sessions) s.tick(now)
    for (const { load } of this.saves.values()) this.look(load)
    this.pump()
  }

  // Finds out who has a file. Their answers start the pieces moving.
  look(load) {
    for (const s of this.sessions) s.ask([load.hash])
    this.pump()
  }

  // Tells everyone who asked about this file, at most once a second.
  changed(hash) {
    for (const s of this.sessions) if (s.asked.has(hash)) s.news.add(hash)
    if (this.telling || this.closed) return
    this.telling = setTimeout(() => {
      this.telling = null
      for (const s of this.sessions) s.tell()
    }, 1000)
  }

  load(item) {
    let load = this.loads.get(item.hash)
    if (!load) {
      load = new Load(this, item)
      for (let n = 0; n < load.count; n++) if (this.cache.pieces.has(item.hash + '/' + n)) mark(load.bits, n)
      this.loads.set(item.hash, load)
    }
    load.author = item.author
    load.last = Date.now()
    return load
  }

  // Hands the next pieces to the people who are least busy. The person who added a file
  // comes last: in a large room its other holders carry most of the work.
  pump() {
    if (this.closed) return
    for (const load of this.loads.values()) {
      const total = Math.max(8, Math.floor(16 * 1024 * 1024 / load.piece))
      const each = Math.max(2, Math.floor(1024 * 1024 / load.piece))
      const first = this.author(load).map(d => d.key)
      const rate = s => s.busy + (first.includes(s.peer) ? 1.5 : 0)
      const ready = [...this.sessions].filter(s => s.have.has(load.hash))
      for (const n of load.next()) {
        if (load.flying.size >= total || !ready.some(s => s.busy < each)) break
        if (load.flying.has(n)) continue
        let best = null
        for (const s of ready) {
          if (s.busy < each && (n === MAP || has(s.have.get(load.hash), n)) && (!best || rate(s) < rate(best))) best = s
        }
        best?.get(load, n)
      }
    }
  }

  author(load) {
    const member = this.room.meta?.members.find(m => m.key === load.author)
    return member ? devices(member) : []
  }

  // In a large room not everyone is connected. Go straight to the person who added the file.
  seek(load, on) {
    if (on === !!load.sought || (on && load.author === this.room.me?.key)) return
    if (on && [...this.sessions].some(s => s.have.has(load.hash))) return
    if (on) load.sought = this.author(load).map(d => d.key).filter(k => ![...this.sessions].some(s => s.peer === k))
    for (const k of load.sought) this.net.seek(k, on)
    if (!on) load.sought = null
  }

  // One piece, from this device or from someone else.
  async piece(item, n) {
    const here = await this.local(item.hash, n)
    if (here) return here
    const load = this.load(item)
    if (!load.map) load.map = await this.mapOf(item.hash, item.size)
    return load.want(n)
  }

  async read({ id, offset, length }) {
    const item = await this.item(id)
    if (item.kind !== 'file' || !Number.isSafeInteger(offset) || offset < 0 || offset >= item.size ||
        !Number.isSafeInteger(length) || length < 1) throw new Error('Invalid read')
    const size = pieceOf(item.size)
    const n = Math.floor(offset / size)
    const from = offset - n * size
    const end = Math.min(from + Math.min(length, READ), size, item.size - n * size)
    const kept = await this.kept(item.hash)
    if (kept) return { data: b4a.toString(await readAt(kept.path, offset, end - from), 'base64') }
    this.readAhead(item, n)
    const at = item.hash + '/' + n
    if (this.recent?.at !== at) this.recent = { at, data: await this.piece(item, n) }
    const data = this.recent.at === at ? this.recent.data : await this.piece(item, n)
    return { data: b4a.toString(data.subarray(from, end), 'base64') }
  }

  // The next pieces come while this one plays.
  readAhead(item, n) {
    const load = this.load(item)
    const count = Math.max(2, Math.floor(6 * 1024 * 1024 / load.piece))
    load.ahead.clear()
    for (let i = n + 1; i <= n + count && i < load.count; i++) {
      if (!has(load.save?.bits, i) && !this.cache.pieces.has(item.hash + '/' + i)) load.ahead.add(i)
    }
  }

  // The preview of a file. People who saw it keep it for the others.
  async thumb({ id }) {
    const item = await this.item(id)
    if (!item.thumb) return { path: null }
    const kept = await this.kept(item.thumb)
    if (kept) return { path: kept.path }
    const data = await this.piece({ hash: item.thumb, size: item.thumbSize, author: item.author }, 0)
    return { path: await this.keepThumb(item.thumb, data) }
  }

  async keepThumb(hash, data) {
    const dir = path.join(this.dir, 'thumbs')
    const file = path.join(dir, hash.slice(0, 32) + '.jpg')
    await files.mkdir(dir, { recursive: true })
    await files.writeFile(file, data)
    await this.keepMap(hash, crypto.hash(data))
    await this.hold(hash, file, data.length)
    return file
  }

  async list({ vault, folder = null, after = null, limit = 200 }) {
    if (!channelId(vault) || (folder !== null && !messageId(folder)) || !Number.isSafeInteger(limit) || limit < 1) {
      throw new Error('Invalid folder')
    }
    const prefix = 'file!' + vault + '!' + (folder || 'root')
    if (after !== null && (typeof after !== 'string' || !after.startsWith(prefix + '!'))) throw new Error('Invalid cursor')
    const above = await trail(this.view, vault, folder)
    if (!above) throw new Error('This folder is no longer here')
    const items = []
    let next = null
    const range = { lt: prefix + '"', limit: Math.min(limit, 500) + 1 }
    if (after === null) range.gte = prefix + '!'
    else range.gt = after
    for await (const node of this.scan(range)) {
      if (items.length === range.limit - 1) next = items[items.length - 1].at
      else items.push({ at: node.key, ...node.value })
    }
    const names = []
    for (const id of above.reverse()) {
      const { name, author } = await this.item(id)
      names.push({ id, name, author })
    }
    return { items: await this.describe(items), next, trail: names }
  }

  // Looks through the whole vault, folder by folder.
  async find({ vault, text }) {
    if (!channelId(vault) || typeof text !== 'string' || !text.trim() || text.length > 100) throw new Error('Invalid search')
    const words = text.toLowerCase().split(/\s+/).filter(Boolean)
    const items = []
    const prefix = 'file!' + vault
    let more = false
    for await (const { value } of this.scan({ gte: prefix + '!', lt: prefix + '"' })) {
      const name = value.name.toLowerCase()
      if (!words.every(w => name.includes(w))) continue
      if (items.length === 200) {
        more = true
        break
      }
      items.push(value)
    }
    return { items: await this.describe(items), more }
  }

  async describe(items) {
    return Promise.all(items.map(async ({ at, ...item }) => {
      if (item.kind !== 'file') return item
      const kept = await this.kept(item.hash)
      const save = this.saves.get(item.id)
      return { ...item, path: kept?.path ?? null, saving: save ? save.done : null }
    }))
  }

  // Counts who can send these files right now.
  async who({ ids }) {
    if (!Array.isArray(ids) || ids.length > 500) throw new Error('Invalid files')
    const hashes = []
    for (const id of ids) {
      const item = await this.item(id).catch(() => null)
      if (item?.hash) hashes.push(item.hash)
    }
    for (const s of this.sessions) s.ask(hashes)
    this.watched = new Set(hashes)
    this.report()
  }

  report() {
    if (!this.watched || this.reporting || this.closed) return
    this.reporting = setTimeout(() => {
      this.reporting = null
      const list = [...this.watched].map(hash =>
        [hash, [...this.sessions].filter(s => s.have.get(hash) === true).length])
      const text = JSON.stringify(list)
      if (text !== this.reported) this.emit({ e: 'vault.online', files: list })
      this.reported = text
    }, 150)
  }

  async folder({ id, vault, parent = null, name }) {
    await append(this.room.base, { t: 'vault.add', id, vault, parent, kind: 'folder', name, ts: Date.now() })
    await this.room.publish()
  }

  // Works out the hashes of a file and puts it in the vault. The file stays where it is.
  add({ id, vault, parent = null, path: file, name, thumb = null }) {
    if (!messageId(id) || !channelId(vault) || typeof file !== 'string' || !fileName(name) ||
        (thumb !== null && typeof thumb !== 'string') || this.adding.has(id)) throw new Error('This file cannot be added')
    if (this.adding.size >= 2000) throw new Error('Wait until the other files are in')
    const job = { id, vault, parent, file, name, thumb, size: 0, done: 0 }
    this.adding.set(id, job)
    this.jobs = this.jobs.then(() => this.include(job)).catch(err => {
      this.emit({ e: 'vault.job', id, vault, name, state: 'failed', error: job.stopped ? '' : err.message || 'This file cannot be added' })
    }).finally(() => this.adding.delete(id))
  }

  async include(job) {
    const { id, vault, parent, file, name, thumb } = job
    const st = await files.stat(file).catch(() => null)
    if (!st?.isFile()) throw new Error('This file cannot be read')
    if (!st.size) throw new Error('This file is empty')
    if (st.size > FILE) throw new Error('This file is too large')
    const size = pieceOf(st.size)
    const map = b4a.alloc(countOf(st.size) * 32)
    let told = 0
    await handle(file, 'r', async fd => {
      const buf = b4a.allocUnsafe(size)
      for (let n = 0; n * 32 < map.length; n++) {
        if (this.closed || job.stopped) throw new Error('Stopped')
        const length = Math.min(size, st.size - n * size)
        let got = 0
        while (got < length) {
          const at = n * size + got
          const count = globalThis.Bare
            ? await fs.read(fd, buf, got, length - got, at)
            : (await fd.read(buf, got, length - got, at)).bytesRead
          if (!count) throw new Error('This file changed')
          got += count
        }
        map.set(crypto.hash(buf.subarray(0, length)), n * 32)
        if (Date.now() - told > 200) {
          told = Date.now()
          this.emit({ e: 'vault.job', id, vault, name, state: 'adding', size: st.size, done: n * size + length })
        }
      }
    })
    const hash = rootOf(st.size, map)
    const op = { t: 'vault.add', id, vault, parent, kind: 'file', name, size: st.size, hash, ts: Date.now() }
    if (thumb) {
      const data = b4a.from(thumb, 'base64')
      if (data.length && data.length <= THUMB) {
        op.thumb = rootOf(data.length, crypto.hash(data))
        op.thumbSize = data.length
        await this.keepThumb(op.thumb, data)
      }
    }
    await this.keepMap(hash, map)
    await this.hold(hash, file, st.size)
    await append(this.room.base, op)
    await this.room.publish()
    this.emit({ e: 'vault.job', id, vault, name, state: 'added', size: st.size, done: st.size })
  }

  async edit({ id, name, parent = null }) {
    await append(this.room.base, { t: 'vault.edit', id, name, parent })
    await this.room.publish()
  }

  // A folder goes with everything in it, if this person may remove all of that.
  async remove({ id }) {
    const list = [await this.item(id)]
    for (let i = 0; i < list.length; i++) {
      if (list[i].kind !== 'folder') continue
      const prefix = 'file!' + list[i].vault + '!' + list[i].id
      for await (const { value } of this.scan({ gte: prefix + '!', lt: prefix + '"' })) list.push(value)
    }
    const { me, meta } = this.room
    const mine = item => item.author === me?.key || (rank(me?.role) >= 1 &&
      rank(me.role) > rank(meta.members.find(m => m.key === item.author)?.role))
    if (!list.every(mine)) {
      throw new Error(list.length > 1 ? 'There are files of other people in this folder' : 'Only the person who added this can remove it')
    }
    for (const item of list.reverse()) await append(this.room.base, { t: 'vault.remove', id: item.id })
    await this.room.publish()
    for (const { hash, thumb } of list) {
      for (const h of [hash, thumb]) if (h && this.held.has(h) && !await this.allowed(h)) await this.drop(h)
    }
  }

  job(save, state = 'saving', error) {
    const now = Date.now()
    if (state === 'saving' && now - (save.told || 0) < 200) return
    save.told = now
    const { item: { id, vault, name, size }, done } = save
    this.emit({ e: 'vault.job', id, vault, name, state, size, done, path: save.path, error })
  }

  async keep({ id, dir }) {
    const item = await this.item(id)
    if (item.kind !== 'file' || typeof dir !== 'string' || !dir) throw new Error('This cannot be saved')
    if (this.saves.has(id)) return
    const kept = await this.kept(item.hash)
    if (kept) return { path: kept.path }
    await files.mkdir(dir, { recursive: true })
    const dot = item.name.lastIndexOf('.')
    const [stem, ext] = dot > 0 ? [item.name.slice(0, dot), item.name.slice(dot)] : [item.name, '']
    const taken = new Set([...this.saves.values()].map(s => s.path))
    let file = path.join(dir, item.name)
    for (let i = 2; taken.has(file) || fs.existsSync(file) || fs.existsSync(file + '.part'); i++) {
      file = path.join(dir, stem + ' (' + i + ')' + ext)
    }
    if (this.loads.get(item.hash)?.save) throw new Error('This file is already being saved')
    this.save(item, file)
    return { path: file }
  }

  save(item, file) {
    const load = this.load(item)
    const save = new Save(load, item, file)
    this.saves.set(item.id, save)
    this.store()
    this.job(save)
    this.begin(save).catch(() => this.stop(item.id, 'This file cannot be saved there'))
  }

  async begin(save) {
    const { load, item } = save
    if (!load.map) load.map = await this.mapOf(item.hash, item.size)
    const st = await files.stat(save.part).catch(() => null)
    if (st) await this.check(save, st.size)
    else await files.writeFile(save.part, b4a.alloc(0))
    if (save.stopped || this.closed) return
    load.save = save
    // Whatever was watched before does not have to come again.
    for (let n = 0; n < load.count && load.map && !save.stopped; n++) {
      const data = !has(save.bits, n) && has(load.bits, n) && await this.cache.get(item.hash, n)
      if (data) await save.put(n, data)
    }
    if (save.stopped || this.closed) return
    if (!save.left) await this.finish(save)
    else this.look(load)
  }

  // Sandio was closed in the middle: the pieces that are right stay.
  async check(save, size) {
    const { load } = save
    if (!load.map) return
    for (let n = 0; n < load.count && !this.closed; n++) {
      const at = n * load.piece
      if (at + load.length(n) > size) break
      const data = await readAt(save.part, at, load.length(n))
      if (b4a.equals(crypto.hash(data), load.map.subarray(n * 32, n * 32 + 32))) save.add(n)
    }
  }

  async finish(save) {
    if (save.finished) return
    save.finished = true
    const { load, item } = save
    // Windows then treats it like any other file from someone else.
    if (windows) await files.writeFile(save.part + ':Zone.Identifier', '[ZoneTransfer]\r\nZoneId=3\r\n').catch(() => {})
    try {
      await files.rename(save.part, save.path)
      await this.hold(item.hash, save.path, item.size)
    } catch {
      return this.stop(item.id, 'This file cannot be saved there')
    }
    load.save = null
    this.saves.delete(item.id)
    this.store()
    this.job(save, 'saved')
  }

  async stop(id, error) {
    const adding = this.adding.get(id)
    if (adding) adding.stopped = true
    const save = this.saves.get(id)
    if (!save) return
    save.stopped = true
    if (save.load.save === save) save.load.save = null
    this.saves.delete(id)
    this.store()
    await files.rm(save.part, { force: true }).catch(() => {})
    this.job(save, 'failed', error || '')
  }

  async command(cmd) {
    if (!this.room.me) throw new Error('Not a member')
    switch (cmd.c) {
      case 'vault.list': return this.list(cmd)
      case 'vault.find': return this.find(cmd)
      case 'vault.read': return this.read(cmd)
      case 'vault.thumb': return this.thumb(cmd)
      case 'vault.who': return this.who(cmd)
      case 'vault.folder': return this.folder(cmd)
      case 'vault.add': return this.add(cmd)
      case 'vault.edit': return this.edit(cmd)
      case 'vault.remove': return this.remove(cmd)
      case 'vault.save': return this.keep(cmd)
      case 'vault.stop': return this.stop(cmd.id)
      default: throw new Error('Unknown command')
    }
  }

  attach(conn, mux) {
    const spec = { protocol, id: this.room.topic.memberTopic }
    const start = () => {
      if (!this.closed && !conn.destroying) new Session(this, conn, mux, spec)
    }
    mux.pair(spec, start)
    start()
  }

  close(forget) {
    if (this.closed) return
    if (!forget && (this.storing || this.saves.size)) this.write()
    this.closed = true
    clearInterval(this.timer)
    clearTimeout(this.storing)
    clearTimeout(this.telling)
    clearTimeout(this.reporting)
    for (const load of this.loads.values()) load.fail(new Error('Closed'))
    for (const s of [...this.sessions]) s.channel.close()
    if (!forget) return
    // A room that is gone leaves no halves of its files behind. Finished ones belong to the person.
    for (const save of this.saves.values()) save.stopped = true
    for (const { path: file } of [...this.saves.values(), ...this.resume]) fs.rmSync(file + '.part', { force: true })
    fs.rmSync(this.dir, { recursive: true, force: true })
  }
}

class Session {
  constructor(vault, conn, mux, spec) {
    this.vault = vault
    this.peer = hex(conn.remotePublicKey)
    this.asked = new Set()
    this.news = new Set()
    this.sent = new Map()
    this.have = new Map()
    this.gets = new Map()
    this.queue = []
    this.next = 1
    const channel = mux.createChannel({
      ...spec,
      onopen: () => {
        vault.sessions.add(this)
        this.ask([...vault.watched || [], ...vault.loads.keys()])
      },
      onclose: () => {
        vault.sessions.delete(this)
        this.closed = true
        this.drained?.()
        for (const { load, n } of this.gets.values()) load.flying.delete(n)
        this.gets.clear()
        vault.report()
        vault.pump()
      },
      ondrain: () => this.drained?.(),
      messages: [{ onmessage: data => this.guard(() => this.receive(data)) },
        { onmessage: data => this.guard(() => this.chunk(data)) }]
    })
    if (!channel) return
    this.channel = channel
    channel.open()
  }

  get busy() {
    return this.gets.size
  }

  guard(run) {
    if (this.channel.closed) return
    try {
      if (run() !== false) return
    } catch {
      // A bad message.
    }
    this.channel.close()
  }

  json(value) {
    if (!this.closed) this.channel.messages[0].send(b4a.from(JSON.stringify(value)))
  }

  // Asks once. The other end tells about changes by itself.
  ask(hashes) {
    if (this.sent.size + hashes.length > 8000) {
      this.sent.clear()
      this.have.clear()
    }
    const list = hashes.filter(h => !this.sent.has(h))
    for (const h of list) this.sent.set(h, true)
    for (let i = 0; i < list.length; i += 200) this.json({ t: 'ask', files: list.slice(i, i + 200) })
  }

  receive(data) {
    if (data.length > 128 * 1024) return false
    const msg = JSON.parse(b4a.toString(data))
    switch (msg?.t) {
      case 'ask':
        if (!Array.isArray(msg.files) || msg.files.length > 200 || !msg.files.every(key)) return false
        if (this.asked.size + msg.files.length > 10000) this.asked.clear()
        for (const h of msg.files) {
          this.asked.add(h)
          this.news.add(h)
        }
        this.tell()
        return
      case 'have': return this.heard(msg.files)
      case 'get': {
        const { id, file, n } = msg
        if (!Number.isInteger(id) || id < 0 || id > 0xffffffff || !key(file) || !Number.isSafeInteger(n) || n < MAP ||
            this.queue.length >= 64) return false
        this.queue.push({ id, file, n })
        this.serve()
        return
      }
      case 'no': {
        const get = this.gets.get(msg.id)
        if (get) this.miss(msg.id, get)
        return
      }
      default: return false
    }
  }

  heard(list) {
    if (!Array.isArray(list) || list.length > 200) return false
    for (const entry of list) {
      if (!Array.isArray(entry) || !key(entry[0])) return false
      const [hash, state] = entry
      if (!this.sent.has(hash)) continue
      if (state === 0) this.have.delete(hash)
      else if (state === 1) this.have.set(hash, true)
      else if (typeof state === 'string' && state.length <= 2736) this.have.set(hash, b4a.from(state, 'base64'))
      else return false
    }
    this.vault.report()
    this.vault.pump()
  }

  async tell() {
    if (this.telling || !this.news.size) return
    this.telling = true
    try {
      while (this.news.size && !this.closed) {
        const batch = [...this.news].slice(0, 32)
        const list = []
        for (const hash of batch) {
          this.news.delete(hash)
          const state = await this.vault.state(hash)
          list.push([hash, state === true ? 1 : state ? b4a.toString(state, 'base64') : 0])
        }
        this.json({ t: 'have', files: list })
      }
    } catch {
      // The room closed meanwhile.
    } finally {
      this.telling = false
    }
  }

  get(load, n) {
    const id = this.next
    this.next = (this.next % 0xffffffff) + 1
    this.gets.set(id, { load, n, parts: [], size: 0, at: Date.now() })
    load.flying.set(n, this)
    this.json({ t: 'get', id, file: load.hash, n })
  }

  miss(id, { load, n }) {
    this.gets.delete(id)
    load.flying.delete(n)
    this.have.delete(load.hash)
    this.vault.report()
    this.vault.pump()
  }

  chunk(data) {
    if (data.length < 5) return false
    const id = b4a.readUInt32LE(data, 0)
    const get = this.gets.get(id)
    if (!get) return // Given up on, but it was already on its way.
    const { load, n } = get
    get.at = Date.now()
    get.size += data.length - 4
    if (get.size > load.length(n)) return false
    get.parts.push(b4a.from(data.subarray(4)))
    if (get.size < load.length(n)) return
    this.gets.delete(id)
    load.got(n, b4a.concat(get.parts)).catch(() => false).then(good => {
      load.flying.delete(n)
      // Wrong data. Get this file from somebody else.
      if (!good) this.have.delete(load.hash)
      this.vault.pump()
    })
  }

  tick(now) {
    for (const [id, get] of this.gets) if (now - get.at > 20000) this.miss(id, get)
  }

  async serve() {
    if (this.serving) return
    this.serving = true
    const { vault } = this
    while (this.queue.length && !this.closed) {
      const { id, file, n } = this.queue.shift()
      await vault.turns.take()
      try {
        const data = await vault.allowed(file) ? await this.data(file, n) : null
        if (!data) this.json({ t: 'no', id })
        for (let at = 0; data && at < data.length && !this.closed; at += CHUNK) {
          const part = data.subarray(at, at + CHUNK)
          const buf = b4a.allocUnsafe(4 + part.length)
          b4a.writeUInt32LE(buf, id, 0)
          buf.set(part, 4)
          this.channel.messages[1].send(buf)
          // Waits for the connection, so voice on it keeps going.
          if (!this.channel.drained) await new Promise(resolve => { this.drained = resolve })
          this.drained = null
        }
      } catch {
        this.json({ t: 'no', id })
      } finally {
        vault.turns.give()
      }
    }
    this.serving = false
  }

  async data(file, n) {
    const { vault } = this
    if (n === MAP) {
      const map = vault.loads.get(file)?.map
      return map || files.readFile(vault.mapFile(file)).catch(() => null)
    }
    const h = vault.held.get(file)
    const size = h ? h.size : vault.loads.get(file)?.size
    return size && n < countOf(size) ? vault.local(file, n) : null
  }
}

module.exports = { Vault, Cache, Turns, pieceOf, rootOf }
