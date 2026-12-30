// Use the raw Ed25519 seed exported by Sparkle. Only the public key or a
// detached signature may reach stdout. No key files or private arguments.
import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto'
import { readFileSync } from 'node:fs'

const seed = Buffer.from(process.env.SPARKLE_PRIVATE_KEY || '', 'base64')
delete process.env.SPARKLE_PRIVATE_KEY
if (seed.length !== 32) throw Error('Missing or invalid SPARKLE_PRIVATE_KEY')
const key = createPrivateKey({
  format: 'der', type: 'pkcs8',
  key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed])
})
const pub = createPublicKey(key)
const raw = pub.export({ format: 'der', type: 'spki' }).subarray(-32).toString('base64')
if (process.argv.length === 2) {
  console.log(raw)
} else {
  if (raw !== process.env.SPARKLE_PUBLIC_KEY) throw Error('Update key mismatch')
  const bytes = readFileSync(process.argv[2])
  const signature = sign(null, bytes, key)
  if (!verify(null, bytes, pub, signature)) throw Error('Invalid update signature')
  console.log(signature.toString('base64'))
}
