const Net = require('./net')

class Engine {
  constructor(io, createCommunity) {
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
      if (this.createCommunity) this.community = await this.createCommunity(net, opts)
      else if (opts.rooms.length) throw new Error('Community module unavailable')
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
      case 'dial':
        if (!this.net.lan) throw new Error('LAN disabled')
        return this.net.lan.dial(cmd.addr)
      case 'room.active':
        if (cmd.room !== null && !this.net.rooms.has(cmd.room)) throw new Error('Unknown room')
        this.net.activate(cmd.room)
        return
      case 'link.close':
        return this.net.links.close(cmd.link)
      default:
        if (!this.community) throw new Error('Community module unavailable')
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
