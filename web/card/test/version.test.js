import test from 'node:test';
import assert from 'node:assert/strict';
import { readdir, readFile, mkdir, mkdtemp, copyFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { setVersion } from '../set-version.mjs';

const root = new URL('../', import.meta.url);

async function checkVersion(directory) {
  const { version } = JSON.parse(await readFile(new URL('package.json', directory), 'utf8'));
  const html = await readFile(new URL('index.html', directory), 'utf8');
  const match = html.match(/<script type="importmap">([\s\S]*?)<\/script>/);
  assert(match, 'The page needs an import map');
  const { imports } = JSON.parse(match[1]);
  const files = [];
  async function walk(path) {
    for (const entry of await readdir(new URL(path, directory), { withFileTypes: true })) {
      if (entry.isDirectory()) await walk(`${path}${entry.name}/`);
      else if (entry.isFile() && entry.name.endsWith('.js')) files.push(`./${path}${entry.name}`);
    }
  }
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    if (entry.isFile() && entry.name.endsWith('.js')) files.push(`./${entry.name}`);
  }
  await walk('lib/');
  assert.deepEqual(Object.keys(imports).sort(), files.sort());
  for (const path of files) assert.equal(imports[path], `${path}?v=${version}`, path);
  assert(html.includes(`<script type="module" src="app.js?v=${version}"></script>`));
  assert(html.indexOf('type="importmap"') < html.indexOf('type="module"'));
  const hash = createHash('sha256').update(match[1]).digest('base64');
  assert(html.includes(`script-src 'self' 'sha256-${hash}';`), 'CSP must allow this exact import map');
  assert(!html.includes("'unsafe-inline'"));
  assert(!/http-equiv="Cache-Control"/i.test(html));
}

test('GB-434g: every page module uses the package version and the import map is allowed by CSP', async () => {
  await checkVersion(root);
});

test('GB-434g: version command updates every module, bootstrap and CSP; repeated runs are stable', async () => {
  const tmp = new URL('./tmp/', import.meta.url);
  await mkdir(tmp, { recursive: true });
  const directory = new URL(`${await mkdtemp(new URL('version-', tmp))}/`, 'file:');
  await mkdir(new URL('lib/nested/', directory), { recursive: true });
  await copyFile(new URL('index.html', root), new URL('index.html', directory));
  await copyFile(new URL('package.json', root), new URL('package.json', directory));
  for (const path of ['app.js', 'lib/new.js', 'lib/nested/extra.js']) {
    await copyFile(new URL('app.js', root), new URL(path, directory));
  }
  await setVersion('2.3.4', directory);
  await checkVersion(directory);
  const html = await readFile(new URL('index.html', directory), 'utf8');
  await setVersion('2.3.4', directory);
  assert.equal(await readFile(new URL('index.html', directory), 'utf8'), html);
  await setVersion('2.3.5-beta.1', directory);
  await checkVersion(directory);
  await assert.rejects(setVersion('bad version', directory), /Usage/);
});

test('GB-434g: local server binds loopback and sends no-store for HTML and versioned modules', async () => {
  await mkdir(new URL('./tmp/', import.meta.url), { recursive: true });
  const script = `
import importlib.util
import io
import os
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('card_serve', 'web/card/serve.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

class Socket:
    def __init__(self, path):
        self.request = io.BytesIO(('GET ' + path + ' HTTP/1.0\\r\\n\\r\\n').encode())
        self.response = bytearray()
    def makefile(self, *args):
        return self.request
    def sendall(self, data):
        self.response.extend(data)

os.chdir('web/card/test/tmp')
with patch.object(module.http.server, 'ThreadingHTTPServer') as server:
    with patch.object(module.sys, 'argv', ['serve.py', '8435']):
        module.main()
    address, handler = server.call_args.args
    assert address == ('127.0.0.1', 8435), address
    for path in ['/', '/lib/art.js?v=1.0.0']:
        connection = Socket(path)
        handler(connection, ('127.0.0.1', 12345), object())
        headers, body = bytes(connection.response).split(b'\\r\\n\\r\\n', 1)
        assert b'200 OK' in headers, headers
        assert b'Cache-Control: no-store' in headers, headers
        assert body
`;
  const result = spawnSync('python3', ['-B', '-c', script], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
});
