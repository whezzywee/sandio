const b4a = require('b4a')
const crypto = require('hypercore-crypto')
const sodium = require('sodium-universal')
const { hex, bytes, key } = require('./rules')

function hash(secret, ...parts) {
  const out = b4a.alloc(32)
  sodium.crypto_generichash_batch(out, parts.map(p => typeof p === 'string' ? b4a.from(p) : p), secret)
  return out
}

// Shows that both ends hold the same code, then gives them numbers to compare.
class Proof {
  constructor(conn, psk) {
    this.conn = conn
    this.psk = psk
    this.secret = crypto.randomBytes(32)
    this.nonce = hex(this.secret)
  }

  prove(initiator) {
    return hash(this.psk, initiator ? 'initiator' : 'responder', this.conn.handshakeHash)
  }

  // Both sides commit to a nonce before either is revealed. Otherwise someone with the
  // code could sit in the middle and search for two handshakes with equal numbers.
  commit(nonce, initiator) {
    return hash(nonce, 'sandio/check-commit/v1', initiator ? 'initiator' : 'responder', this.conn.handshakeHash)
  }

  get handshake() {
    const { isInitiator } = this.conn
    return b4a.concat([this.prove(isInitiator), this.commit(this.secret, isInitiator)])
  }

  accept(data) {
    if (data.length !== 64 ||
        !sodium.sodium_memcmp(data.subarray(0, 32), this.prove(!this.conn.isInitiator))) return false
    this.commitment = b4a.from(data.subarray(32))
    return true
  }

  reveal(theirs) {
    const { isInitiator, handshakeHash } = this.conn
    if (!key(theirs) || !b4a.equals(this.commit(bytes(theirs), !isInitiator), this.commitment)) return false
    const pair = isInitiator ? [this.secret, bytes(theirs)] : [bytes(theirs), this.secret]
    this.check = hash(handshakeHash, 'sandio/check/v1', ...pair).subarray(0, 6)
    return true
  }
}

module.exports = { hash, Proof }
