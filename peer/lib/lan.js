const os = globalThis.Bare ? require('bare-os') : process.getBuiltinModule('os')
const tcp = globalThis.Bare ? require('bare-tcp') : process.getBuiltinModule('net')
const udp = globalThis.Bare ? require('bare-dgram') : process.getBuiltinModule('dgram')
const Noise = require('@hyperswarm/secret-stream')
const crypto = require('hypercore-crypto')
const b4a = require('b4a')

const MARK = b4a.from('sandio-lan-1')
const loopback = ip => ipv4(ip) >>> 24 === 127
const MAX_SOCKETS = 64

function ipv4(ip) {
  if (typeof ip !== 'string' || !tcp.isIPv4(ip)) return -1
  return ip.split('.').reduce((n, octet) => n * 256 + Number(octet), 0)
}

function local(n) {
  return n >>> 24 === 10 || n >>> 20 === 0xac1 || n >>> 16 === 0xc0a8 || n >>> 16 === 0xa9fe
}

function networks(interfaces) {
  const nets = []
  for (const [name, addresses] of Object.entries(interfaces)) {
    if (/vpn|tun|tailscale|zerotier|wireguard|tap\b|ppp/i.test(name)) continue
    for (const { address, netmask, internal } of addresses || []) {
      const ip = ipv4(address)
      const mask = ipv4(netmask)
      const hosts = ~mask >>> 0
      if (internal || !local(ip) || hosts < 3 || hosts > 0xffffff || (hosts & (hosts + 1))) continue
      const base = (ip & mask) >>> 0
      const end = base + hosts
      if (ip === base || ip === end) continue
      const broadcast = [24, 16, 8, 0].map(n => (end >>> n) & 255).join('.')
      nets.push({ address, ip, base, end, broadcast })
    }
  }
  return nets
}

function accepts(nets, host, address) {
  const other = ipv4(host)
  return local(other) && !nets.some(n => n.ip === other) &&
    nets.some(n => (!address || address === n.address) && other > n.base && other < n.end)
}

class Lan {
  constructor(net, port, bind = '0.0.0.0') {
    this.net = net
    this.port = port
    this.bind = bind
    this.sockets = new Set()
    this.manual = new Map()
    this.dialing = new Set()
    this.beacons = new Set()
    this.closed = false
    this.server = tcp.createServer(socket => this.track(socket))
    this.udp = udp.createSocket('udp4')
    const failed = () => {
      if (!this.closed) net.lanStatus([], true)
    }
    this.server.on('error', failed)
    this.udp.on('error', failed)
    this.udp.on('message', (msg, r) => this.beacon(msg, r))
    this.server.on('listening', () => {
      if (this.closed) return this.server.close()
      this.port = this.server.address().port
      this.udp.bind(this.port, bind)
    })
    this.udp.on('listening', () => {
      if (this.closed) return this.udp.close()
      try {
        this.udp.setBroadcast(true)
        this.udp.setTTL(1)
      } catch {
        return failed()
      }
      this.timer = setInterval(() => this.tick(), 1500)
      this.tick()
    })
    this.server.listen(port, bind)
  }

  interfaces() {
    try {
      return networks(os.networkInterfaces())
    } catch {
      return []
    }
  }

  allowed(host, address) {
    // Only an explicitly loopback-bound listener can accept loopback peers.
    if (loopback(this.bind)) return loopback(host) && (!address || loopback(address))
    return accepts(this.interfaces(), host, address)
  }

  topics(topics) {
    this.beacons.clear()
    for (const topic of topics) {
      const tag = crypto.hash([MARK, topic]).subarray(0, 16)
      this.beacons.add(b4a.toString(b4a.concat([MARK, tag]), 'hex'))
    }
  }

  tick() {
    const nets = loopback(this.bind) ? [] : this.interfaces()
    this.net.lanStatus(nets.map(n => n.address), false)
    for (const n of nets) {
      for (const hex of this.beacons) {
        this.udp.send(b4a.from(hex, 'hex'), this.port, n.broadcast, () => {})
      }
    }
    for (const { host, port } of this.manual.values()) this.connect(host, port)
  }

  beacon(msg, { address, port }) {
    if (port !== this.port || msg.length !== MARK.length + 16) return
    if (!this.beacons.has(b4a.toString(msg, 'hex'))) return
    const remote = ipv4(address)
    if (loopback(this.bind)) {
      if (loopback(address) && ipv4(this.bind) < remote) this.connect(address, port)
      return
    }
    const nets = this.interfaces()
    if (accepts(nets, address) && nets.some(n => n.ip < remote && n.end > remote)) this.connect(address, port)
  }

  dial(addr) {
    if (typeof addr !== 'string') throw new Error('Invalid LAN address')
    const [host, value, ...rest] = addr.split(':')
    const port = value === undefined ? this.port : Number(value)
    if (rest.length || !Number.isInteger(port) || port < 1 || port > 65535 || !this.allowed(host)) {
      throw new Error('Invalid LAN address')
    }
    if (this.manual.size >= 256 && !this.manual.has(addr)) throw new Error('Too many addresses')
    this.manual.set(addr, { host, port })
    this.connect(host, port)
  }

  connect(host, port) {
    if (this.closed || this.sockets.size >= MAX_SOCKETS || this.dialing.has(host)) return
    if (!this.allowed(host)) return
    for (const socket of this.sockets) {
      if (socket.remoteAddress === host) return
    }
    this.dialing.add(host)
    const socket = tcp.connect(port, host)
    this.track(socket, host)
  }

  track(socket, host) {
    socket.on('error', () => socket.destroy())
    if (this.closed || this.sockets.size >= MAX_SOCKETS) return socket.destroy()
    this.sockets.add(socket)
    const timer = setTimeout(() => socket.destroy(), 5000)
    socket.once('close', () => {
      clearTimeout(timer)
      this.sockets.delete(socket)
      if (host) this.dialing.delete(host)
    })
    const secure = () => {
      const allowed = () => !this.closed && socket.localAddress &&
        (!host || host === socket.remoteAddress) && this.allowed(socket.remoteAddress, socket.localAddress)
      if (!allowed()) return socket.destroy()
      socket.setNoDelay(true)
      socket.setKeepAlive(true, 10000)
      const conn = new Noise(!!host, socket, { keyPair: this.net.keyPair, keepAlive: 5000 })
      conn.on('error', () => {})
      conn.once('open', () => {
        clearTimeout(timer)
        if (!allowed()) return conn.destroy()
        conn.setTimeout(20000)
        this.net.accept(conn, 'lan')
      })
    }
    if (host) socket.once('connect', secure)
    else secure()
  }

  close() {
    this.closed = true
    clearInterval(this.timer)
    for (const socket of this.sockets) socket.destroy()
    if (this.server.listening) this.server.close()
    try {
      this.udp.close()
    } catch {
      // A failed bind leaves Node's UDP socket unbound.
    }
  }
}

module.exports = { Lan, accepts, networks }
