const Net = require('./net')
const backup = require('./backup')
const { key } = require('./rules')
const fs = globalThis.Bare ? require('bare-fs') : process.getBuiltinModule('fs')
const path = globalThis.Bare ? require('bare-path') : process.getBuiltinModule('path')

// Written by a restore, see backup.js.
function logs(home) {
  const file = home && path.join(home, 'logs.json')
  if (!file || !fs.existsSync(file)) return {}
  const all = JSON.parse(fs.readFileSync(file, 'utf8'))
  for (const [room, list] of Object.entries(all)) {
    if (!key(room) || !Array.isArray(list) || !list.every(l => /^[0-9a-f]{32}$/.test(l))) throw new Error('Invalid log list')
  }
  return all
}

class Engine {
  constructor(io, createCommunity = require('./community')) {
    this.io = io
    this.createCommunity = createCommunity
    this.net = null
    this.community = null
  }

  async init(opts) {
    if (this.net || opts.v !== 1 || !Array.isArray(opts.rooms)) throw new Error('Invalid init')
    const net = new Net({ ...opts, logs: logs(opts.home) }, this.io)
    this.net = net
    delete opts.seed
    try {
      this.community = await this.createCommunity(net, opts)
    } catch (err) {
      await this.close()
      throw err
    }
    this.io.event({ e: 'ready', key: net.key })
  }

  async command(cmd) {
    if (cmd.c === 'init') return this.init(cmd)
    if (cmd.c === 'backup.open') return backup.open(cmd)
    if (!this.net) throw new Error('Expected init')
    switch (cmd.c) {
      case 'network':
        return this.net.network(cmd)
      case 'search':
        return this.net.search()
      case 'dial':
        if (!this.net.lan) throw new Error('LAN disabled')
        return this.net.lan.dial(cmd.addr)
      case 'link.close': {
        const link = this.net.links.open.get(cmd.link)
        if (link && !link.room.member) return this.community.command(cmd)
        return this.net.links.close(cmd.link)
      }
      default:
        return this.community.command(cmd)
    }
  }

  async close() {
    const { net, community } = this
    this.net = this.community = null
    await Promise.all([net?.close(), community?.close()])
  }
}

module.exports = Engine
