#!/usr/bin/env node
// Writes recorded.json, the answers the demonstration of the site shows: those a real Mimicway gives with the mocks of
// weather.json, in each state of demo.mjs. Nothing the page shows is typed by hand.
//
//   node site/record.mjs [binary]            (default: target/debug/mimicway)
//   node site/record.mjs --check [binary]    fails when this binary would answer something else
//
// The instance runs on a free port, from a temporary directory deleted at the end, with nothing of the caller's
// environment. The real service, the files of service/ once the site is published, is served from here meanwhile: no
// call leaves the machine.
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { CALL, STATES } from './demo.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const RECORDED = path.join(here, 'recorded.json');
const PUBLISHED = 'https://eoth.github.io/mimicway/';

const listen = (server) => new Promise((done) => server.listen(0, '127.0.0.1', () => done(server.address().port)));

async function freePort() {
  const server = createServer();
  const port = await listen(server);
  await new Promise((done) => server.close(done));
  return port;
}

/** What a Mimicway at this address answers in each state, and how its log says it answered. */
async function answersOf(address, configuration) {
  const answers = {};
  for (const { id, mocked, scenario } of STATES) {
    for (const service of configuration.services) service.is_mocked = mocked;
    // Loaded as a reader loads it: a file that Mimicway would refuse to import is not one to offer.
    const headers = { 'Content-Type': 'application/json' };
    const body = JSON.stringify(configuration);
    const loaded = await fetch(`${address}/api/config`, { method: 'PUT', headers, body });
    if (!loaded.ok) throw new Error(`weather.json is refused: ${await loaded.text()}`);
    const response = await fetch(address + CALL, { headers: scenario ? { 'X-Mimicway-Scenario': scenario } : {} });
    const text = await response.text();
    const [logged] = await (await fetch(`${address}/api/logs?limit=1`)).json();
    if (logged.path !== CALL) throw new Error(`the log names ${logged.path} for ${CALL}`);
    answers[id] = { status: response.status, mode: logged.mode, body: JSON.parse(text) };
  }
  return answers;
}

export async function record(binary) {
  const directory = mkdtempSync(path.join(tmpdir(), 'mimicway-site-'));
  const real = createServer((request, response) => {
    response.setHeader('Content-Type', 'application/json; charset=utf-8');
    response.end(readFileSync(path.join(here, path.posix.normalize(request.url))));
  });
  const target = `http://127.0.0.1:${await listen(real)}/`;
  const port = await freePort();
  const address = `http://127.0.0.1:${port}`;
  const env = { PORT: String(port), DATA_PATH: path.join(directory, 'data') };
  const server = spawn(binary, { cwd: directory, env, stdio: ['ignore', 'pipe', 'pipe'] });
  let said = '';
  for (const stream of [server.stdout, server.stderr]) stream.on('data', (text) => (said += text));
  const ended = new Promise((done) => server.once('error', done).once('exit', done));
  const answers = () =>
    fetch(`${address}/api/services`).then(
      (response) => response.ok,
      () => false,
    );
  try {
    for (let tries = 0; !(await answers()); tries++) {
      if (tries > 100 || server.exitCode !== null || !server.pid) throw new Error(`${binary} did not start:\n${said}`);
      await new Promise((done) => setTimeout(done, 50));
    }
    const mocks = readFileSync(path.join(here, 'weather.json'), 'utf8').replaceAll(PUBLISHED, target);
    return await answersOf(address, JSON.parse(mocks));
  } finally {
    real.close();
    server.kill();
    await ended;
    rmSync(directory, { recursive: true, force: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [binary = path.join(here, '../target/debug/mimicway')] = process.argv.slice(2).filter((a) => a !== '--check');
  const text = `${JSON.stringify(await record(path.resolve(binary)), null, 2)}\n`;
  if (!process.argv.includes('--check')) {
    writeFileSync(RECORDED, text);
    console.log(`The answers in ${STATES.length} states are in ${RECORDED}.`);
  } else if (text !== readFileSync(RECORDED, 'utf8')) {
    console.error('Mimicway no longer answers what the site shows: run node site/record.mjs and read what changed.');
    process.exitCode = 1;
  } else console.log('Mimicway answers what the site shows.');
}
