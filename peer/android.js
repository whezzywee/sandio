// Builds the engine for the phone app: node android.js <output folder> [host ...]
//
// bare-build (bare-lief 0.2.14) adds the engine to Bare's executable and sorts its symbol table.
// It then updates the symbol numbers in every relocation except Android's packed ones, so calls
// such as calloc reach a different function and the program crashes on start. Write those numbers
// again by name. Anything that does not match the original file stops the build.
const { execFileSync } = require('child_process')
const fs = require('fs')
const os = require('os')
const path = require('path')

const abis = { 'android-arm64': 'arm64-v8a', 'android-x64': 'x86_64' }
const PACKED = 0x60000011
const PACKED_SIZE = 0x60000012

class Elf {
  constructor(file) {
    this.data = fs.readFileSync(file)
    this.segments = []
    for (let i = 0, at = this.u64(32); i < this.data.readUInt16LE(56); i++, at += 56) {
      this.segments.push({ type: this.data.readUInt32LE(at), offset: this.u64(at + 8),
        address: this.u64(at + 16), size: this.u64(at + 32) })
    }
    this.tags = new Map()
    this.tagAt = new Map()
    for (let at = this.segments.find(s => s.type === 2).offset; this.u64(at); at += 16) {
      this.tags.set(this.u64(at), this.u64(at + 8))
      this.tagAt.set(this.u64(at), at + 8)
    }
    this.strings = this.offset(this.tags.get(5))
    this.symbols = this.offset(this.tags.get(6))
    this.entry = this.u64(24)
  }

  u64(at) {
    return Number(this.data.readBigUInt64LE(at))
  }

  offset(address) {
    const s = this.segments.find(s => s.type === 1 && address >= s.address && address < s.address + s.size)
    if (!s) throw new Error('Address outside the file')
    return s.offset + address - s.address
  }

  symbol(i) {
    const start = this.strings + this.data.readUInt32LE(this.symbols + 24 * i)
    return this.data.toString('latin1', start, this.data.indexOf(0, start))
  }

  // https://android.googlesource.com/platform/bionic/+/main/linker/linker_reloc_iterators.h
  relocations() {
    let at = this.offset(this.tags.get(PACKED))
    if (this.data.toString('latin1', at, at + 4) !== 'APS2') throw new Error('Expected packed relocations')
    at += 4
    const read = () => {
      let value = 0n
      for (let shift = 0n; ; ) {
        const byte = this.data[at++]
        value |= BigInt(byte & 127) << shift
        shift += 7n
        if (byte < 128) return byte & 64 ? value - (1n << shift) : value
      }
    }
    const list = []
    const count = Number(read())
    let offset = read()
    let addend = 0n
    while (list.length < count) {
      const size = Number(read())
      const flags = read()
      const step = flags & 2n ? read() : null
      const info = flags & 1n ? read() : null
      if (!(flags & 8n)) addend = 0n
      else if (flags & 4n) addend += read()
      for (let i = 0; i < size; i++) {
        offset += step ?? read()
        const id = info ?? read()
        if ((flags & 12n) === 8n) addend += read()
        list.push({ offset, symbol: Number(id >> 32n), type: id & 0xffffffffn, addend })
      }
    }
    return list
  }
}

// One group in which every relocation spells out its offset, symbol and addend.
function pack(list) {
  const out = [...Buffer.from('APS2')]
  const write = value => {
    for (;;) {
      const byte = Number(value & 127n)
      value >>= 7n
      if ((value === 0n && !(byte & 64)) || (value === -1n && byte & 64)) return out.push(byte)
      out.push(byte | 128)
    }
  }
  for (const n of [list.length, 0, list.length, 8]) write(BigInt(n))
  let last = { offset: 0n, addend: 0n }
  for (const r of list) {
    write(r.offset - last.offset)
    write((BigInt(r.symbol) << 32n) | r.type)
    write(r.addend - last.addend)
    last = r
  }
  return Buffer.from(out)
}

function repair(file, original) {
  const from = new Elf(original)
  const to = new Elf(file)
  const shift = BigInt(to.entry - from.entry)
  const numbers = new Map()
  const end = (to.strings - to.symbols) / 24
  for (let i = 0; i < end && to.symbols + 24 * i < to.strings; i++) numbers.set(to.symbol(i), i)
  const list = from.relocations().map(r => {
    const symbol = r.symbol && numbers.get(from.symbol(r.symbol))
    if (symbol === undefined) throw new Error('Missing symbol ' + from.symbol(r.symbol))
    // Only relocations without a symbol hold an address of this file.
    return { ...r, offset: r.offset + shift, symbol, addend: r.symbol ? r.addend : r.addend + shift }
  })
  const damaged = to.relocations()
  if (damaged.length !== list.length || damaged.some((r, i) => r.offset !== list[i].offset ||
      r.type !== list[i].type || r.addend !== list[i].addend)) throw new Error('Unexpected executable layout')
  const start = to.tags.get(PACKED)
  const room = Math.min(...[...to.tags.values()].filter(v => v > start)) - start
  const table = pack(list)
  if (table.length > room) throw new Error('No room for the relocations')
  table.copy(to.data, to.offset(start))
  to.data.writeBigUInt64LE(BigInt(table.length), to.tagAt.get(PACKED_SIZE))
  fs.writeFileSync(file, to.data)

  const fixed = new Elf(file)
  const names = (elf, list) => list.map(r => elf.symbol(r.symbol)).join()
  if (names(fixed, fixed.relocations()) !== names(from, from.relocations())) throw new Error('Repair failed')
  return damaged.filter((r, i) => r.symbol !== list[i].symbol).length
}

const [out, ...hosts] = process.argv.slice(2)
if (!out) throw new Error('Choose an output folder')
const modules = path.join(__dirname, 'node_modules')
for (const host of hosts.length ? hosts : Object.keys(abis)) {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'sandio-android-'))
  execFileSync(process.execPath, [path.join(modules, 'bare-build', 'bin.js'), '--host', host,
    '--format', 'executable', '--base', '.', '--name', 'Sandio-Peer', '--out', temp, 'index.js'],
  { cwd: __dirname, stdio: 'inherit' })
  const built = path.join(temp, host, 'sandio-peer')
  const count = repair(built, path.join(modules, 'bare-build-' + host, 'bare'))
  const dir = path.join(out, abis[host])
  fs.mkdirSync(dir, { recursive: true })
  // Android only installs programs that are named like a library.
  fs.copyFileSync(built, path.join(dir, 'libsandio-peer.so'))
  fs.rmSync(temp, { recursive: true })
  console.log(host + ': repaired ' + count + ' relocations')
}
