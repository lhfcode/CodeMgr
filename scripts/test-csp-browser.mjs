// Run with node scripts/test-csp-browser.mjs (optionally set CSP_BROWSER to a browser executable).
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { constants } from 'node:fs'
import { access, mkdtemp, readFile, rm, stat } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { delimiter, join } from 'node:path'
import { promisify } from 'node:util'

async function findBrowser() {
  const env = process.env
  const names = process.platform === 'win32' ? ['chrome.exe', 'msedge.exe']
    : ['google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser', 'microsoft-edge']
  const candidates = env.CSP_BROWSER ? [env.CSP_BROWSER] : [
    ...[env.ProgramFiles, env['ProgramFiles(x86)'], env.LOCALAPPDATA].filter(Boolean).flatMap(root => [
      join(root, 'Google/Chrome/Application/chrome.exe'), join(root, 'Microsoft/Edge/Application/msedge.exe'),
    ]),
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    ...(env.PATH ?? '').split(delimiter).filter(Boolean).flatMap(dir => names.map(name => join(dir, name))),
  ]
  for (const candidate of candidates) {
    try {
      await access(candidate, constants.X_OK)
      if ((await stat(candidate)).isFile()) return candidate
    } catch (error) {
      if (!['ENOENT', 'ENOTDIR'].includes(error.code)) throw error
    }
  }
  if (env.CSP_BROWSER) throw new Error('CSP_BROWSER does not name an installed executable: ' + env.CSP_BROWSER)
}

async function productionPolicy() {
  const config = JSON.parse(await readFile(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'))
  const csp = config.app.security.csp
  assert.ok(csp, 'Production CSP must be configured')
  const header = typeof csp === 'string' ? csp : Object.entries(csp).map(([key, value]) =>
    key + ' ' + (Array.isArray(value) ? value.join(' ') : value)).join('; ')
  assert.ok(header.trim(), 'Empty production CSP')
  return header
}

// Served as an ordinary, same-origin external script. Check computed styles, not just DOM mutations.
function probe(deniedURL) {
  const result = document.documentElement.dataset
  result.sameOrigin = 'ran'
  document.addEventListener('securitypolicyviolation', e => {
    if (e.disposition !== 'enforce') return
    if (e.effectiveDirective === 'script-src-elem' && e.blockedURI === 'inline') result.scriptViolation = 'yes'
    if (e.effectiveDirective === 'connect-src' && e.blockedURI === deniedURL) result.connectViolation = 'yes'
  })
  const target = document.querySelector('#sample')
  const sheet = document.createElement('style')
  sheet.textContent = '#sample { padding-left: 17px }'
  document.head.append(sheet)
  target.setAttribute('style', 'margin-left: 23px')
  result.styleElement = getComputedStyle(target).paddingLeft
  result.styleAttribute = getComputedStyle(target).marginLeft
  fetch(deniedURL).then(() => { result.fetch = 'allowed' }, () => { result.fetch = 'blocked' })
}

async function listen(handler, servers) {
  const server = createServer(handler)
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
  servers.push(server)
  return 'http://127.0.0.1:' + server.address().port
}

async function run(browser) {
  const csp = await productionPolicy()
  const profile = await mkdtemp(join(tmpdir(), 'codemgr-csp-'))
  const servers = []
  let deniedHits = 0
  try {
    const deniedURL = await listen((_req, res) => {
      deniedHits++
      res.writeHead(200, { 'Access-Control-Allow-Origin': '*' }).end('reachable')
    }, servers) + '/probe'
    const origin = await listen((req, res) => {
      if (req.url === '/') {
        res.writeHead(200, { 'Content-Type': 'text/html', 'Content-Security-Policy': csp })
        res.end('<!doctype html><html><head><title>CSP fixture</title></head><body><div id="sample"></div>' +
          '<script src="/probe.js"></script><script>document.documentElement.dataset.inline="ran"</script></body></html>')
      } else if (req.url === '/probe.js') {
        res.writeHead(200, { 'Content-Type': 'text/javascript' }).end('(' + probe.toString() + ')(' + JSON.stringify(deniedURL) + ')')
      } else res.writeHead(404).end()
    }, servers)
    const { stdout, stderr } = await promisify(execFile)(browser, [
      '--headless', '--dump-dom', '--virtual-time-budget=3000', '--no-first-run', '--no-default-browser-check',
      '--disable-background-networking', '--disable-component-update', '--disable-sync', '--disable-extensions',
      '--proxy-server=http://127.0.0.1:0', '--proxy-bypass-list=127.0.0.1', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
      '--user-data-dir=' + profile, origin + '/',
    ], { timeout: 30000, windowsHide: true })
    const root = stdout.match(/<html(?: [^>]*)?>/i)?.[0] ?? ''
    assert.ok(root, 'Browser did not dump the fixture: ' + stdout.slice(0, 400) + stderr.slice(-1500))
    for (const attr of ['same-origin="ran"', 'style-element="17px"', 'style-attribute="23px"',
      'script-violation="yes"', 'connect-violation="yes"', 'fetch="blocked"']) {
      assert.ok(root.includes(' data-' + attr), 'Missing data-' + attr + ' in ' + root)
    }
    assert.ok(!root.includes(' data-inline='), 'Unexpected inline script execution')
    assert.equal(deniedHits, 0, 'Cross-origin request reached the loopback sink')
    console.log('PASS production CSP: same-origin JS, dynamic style element + attribute, blocked inline JS and cross-origin fetch (0 sink requests).')
  } finally {
    await Promise.all(servers.map(server => new Promise(resolve => {
      server.close(resolve)
      server.closeAllConnections()
    })))
    await rm(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 })
  }
}

const browser = await findBrowser()
if (browser) await run(browser)
else console.log('SKIP production CSP browser test: Chrome/Edge/Chromium not installed (or set CSP_BROWSER).')
