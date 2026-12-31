const Net = require('./net')

class Engine {
  constructor(io, createCommunity = require('./community')) {
    this.io = io
    this.createCommunity = createCommunity
    this.net = null
    this.community = null
  }

  async init(opts) {
    if (this.net || opts.v !== 1 || !Array.isArray(opts.rooms)) throw new Error('Invalid init')
    const net = new Net(opts, this.io)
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
