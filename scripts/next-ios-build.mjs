#!/usr/bin/env node
// Prints the next build number for the iPhone app: one more than the highest
// build uploaded to App Store Connect, so TestFlight reads 1, 2, 3...
//
// Builds uploaded on 2026-12-30 were numbered by the UTC time (202612301951);
// those are skipped, so the count carries on from the plain numbers.
//
// Needs the App Store Connect API key the Release workflow already has:
// APPLE_API_KEY (key ID), APPLE_API_ISSUER and APPLE_API_KEY_PATH (the .p8 file).
// Uses only what Node ships with.
import { createPrivateKey, sign } from 'node:crypto'
import { readFileSync } from 'node:fs'

const BUNDLE_ID = process.env.BUNDLE_ID ?? 'com.cormacrw.cormux.ios'
// Anything this long is a yyyymmddhhmm timestamp, not a count.
const DATE_STYLE = 100_000_000

function env(name) {
  const value = process.env[name]
  if (!value) throw new Error(`${name} isn't set.`)
  return value
}

function token() {
  const b64url = (data) => Buffer.from(data).toString('base64url')
  const now = Math.floor(Date.now() / 1000)
  const header = b64url(
    JSON.stringify({ alg: 'ES256', kid: env('APPLE_API_KEY'), typ: 'JWT' }),
  )
  const claims = b64url(
    JSON.stringify({
      iss: env('APPLE_API_ISSUER'),
      iat: now,
      exp: now + 10 * 60,
      aud: 'appstoreconnect-v1',
    }),
  )
  const key = createPrivateKey(readFileSync(env('APPLE_API_KEY_PATH')))
  const signature = sign('sha256', Buffer.from(`${header}.${claims}`), {
    key,
    dsaEncoding: 'ieee-p1363',
  })
  return `${header}.${claims}.${signature.toString('base64url')}`
}

const auth = { Authorization: `Bearer ${token()}` }

async function get(url) {
  const response = await fetch(url, { headers: auth })
  if (!response.ok) {
    throw new Error(
      `${url} answered ${response.status}: ${await response.text()}`,
    )
  }
  return response.json()
}

const apps = await get(
  `https://api.appstoreconnect.apple.com/v1/apps?filter[bundleId]=${BUNDLE_ID}&fields[apps]=bundleId`,
)
const app = apps.data.find((row) => row.attributes.bundleId === BUNDLE_ID)
if (!app) throw new Error(`App Store Connect has no app ${BUNDLE_ID}.`)

let highest = 0
let next = `https://api.appstoreconnect.apple.com/v1/builds?filter[app]=${app.id}&fields[builds]=version&limit=200`
while (next) {
  const page = await get(next)
  for (const build of page.data) {
    const number = Number(build.attributes.version)
    if (Number.isInteger(number) && number < DATE_STYLE && number > highest) {
      highest = number
    }
  }
  next = page.links?.next
}

console.log(highest + 1)
