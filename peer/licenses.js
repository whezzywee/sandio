// Adds the licence notices for everything inside Sandio-Peer.exe. Run after building it:
//   node licenses.js dist/win32-x64/Sandio-Peer.exe <file to append to>
const fs = require('fs')
const path = require('path')

const native = fs.readFileSync(path.join(__dirname, 'NATIVE-LICENSES.txt'), 'utf8').replace(/\r\n/g, '\n').trim()
const exe = fs.readFileSync(process.argv[2]).toString('latin1')
const locked = JSON.parse(fs.readFileSync(path.join(__dirname, 'package-lock.json'))).packages
const wanted = new Set(['bare-build-win32-x64']) // the Bare runtime that carries the engine
for (const [dir, entry] of Object.entries(locked)) {
  if (dir && !entry.dev && fs.existsSync(path.join(__dirname, dir))) wanted.add(dir.slice('node_modules/'.length))
}
for (const [, name] of exe.matchAll(/"\/node_modules\/((?:@[a-z0-9-]+\/)?[a-z0-9._-]+)\//g)) wanted.add(name)

const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`
const ISC = `Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.`
const TERMS = { MIT, ISC, 'Apache-2.0': 'The Apache License 2.0 is printed in full with the packages above.' }

// Most packages carry the same Apache text, so equal texts are printed once.
const texts = new Map()
const add = (text, label) => texts.set(text, [...(texts.get(text) || []), label])
const bare = []
for (const name of [...wanted].sort()) {
  const dir = path.join(__dirname, 'node_modules', name)
  if (!fs.existsSync(dir)) {
    // Built into Bare rather than installed by npm.
    if (native.split(/[\s,]+/).includes(name)) continue
    throw Error(`${name} is in the engine but has no licence notice. Add it to NATIVE-LICENSES.txt`)
  }
  const pkg = JSON.parse(fs.readFileSync(path.join(dir, 'package.json')))
  const label = `${pkg.name}@${pkg.version} | ${pkg.license}`
  const files = fs.readdirSync(dir).filter(f => /^(licen[cs]e|copying|notice)/i.test(f))
  for (const file of files) add(fs.readFileSync(path.join(dir, file), 'utf8').replace(/\r\n/g, '\n').trim(), label)
  if (files.some(f => !/^notice/i.test(f))) continue
  if (!TERMS[pkg.license]) throw Error(`No licence text for ${label}`)
  const author = (pkg.author && (pkg.author.name || pkg.author)) || `the ${pkg.name} contributors`
  bare.push(`----- ${label} -----\nThe package has no licence file. It declares ${pkg.license}.\nCopyright ${author}\n\n${TERMS[pkg.license]}\n`)
}
const out = ['===== Sandio-Peer.exe =====', '']
for (const [text, labels] of texts) out.push(...labels.map(l => `----- ${l} -----`), text, '')
out.push(...bare, native)
fs.appendFileSync(process.argv[3], out.join('\n').replace(/\n/g, '\r\n') + '\r\n')
console.log(`Licence notices added for ${wanted.size} engine packages`)
