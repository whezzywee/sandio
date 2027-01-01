const b4a = require('b4a')
const { hex, key } = require('./rules')
const { read } = require('./rooms')

const protocol = 'sandio/renew/1'

// After a restore, a person writes in a new log. Their own signature asks for it, and the
// first member who hears it puts it in the room. Any other copy of the account stops there.
class Renew {
  constructor(room) {
    this.room = room
    this.sessions = new Set()
  }

  attach(conn, mux, peer) {
    const { room } = this
    const spec = { protocol, id: room.topic.memberTopic }
    const start = () => {
      if (this.closed || conn.destroying) return
      let heard = false
      const channel = mux.createChannel({
        ...spec,
        onopen: () => {
          this.sessions.add(channel)
          this.ask(channel)
        },
        onclose: () => this.sessions.delete(channel),
        messages: [{ onmessage: data => {
          if (heard || data.length > 1024) return channel.close()
          heard = true
          this.hear(peer, data).catch(() => channel.close())
        } }]
      })
      channel?.open()
    }
    mux.pair(spec, start)
    start()
  }

  async hear(peer, data) {
    const { writer, sig } = JSON.parse(b4a.toString(data))
    const { room } = this
    if (!key(writer) || room.writes || !room.me || !room.meta.members.some(m => m.key === peer && m.writer !== writer)) return
    await room.write({ t: 'member.writer', key: peer, writer, sig })
  }

  ask(channel) {
    const { room } = this
    if (room.writes !== 'waiting' || channel.closed || channel.asked) return
    channel.asked = true
    channel.messages[0].send(b4a.from(JSON.stringify(room.renewal())))
  }

  refresh() {
    for (const channel of this.sessions) this.ask(channel)
  }

  close() {
    this.closed = true
    for (const channel of this.sessions) channel.close()
  }
}

// null: as usual. waiting: nobody has confirmed this copy's new log yet.
// replaced: the account was restored somewhere else, and this copy is the old one.
async function writes({ me, base, app }, view) {
  const local = hex(base.local.key)
  if (me?.key !== app.net.key || me.writer === local) return null
  return await read(view, 'writer!' + local) ? 'replaced' : 'waiting'
}

module.exports = { Renew, writes }
