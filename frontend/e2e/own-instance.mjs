// Starts Mimicway for the specs that need settings the shared server on :7342 does not have (authentication, another
// origin for the API). They need the binary built (`cargo build`) and frontend/dist, like the rest of the suite.
//
// With SYSCALL_TRACES, a directory, each instance runs under scripts/traced.sh and leaves its trace there, which the CI
// judges with the one of the shared server (scripts/syscall-trace.mjs): an instance started any other way escapes it.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(fileURLToPath(new URL('.', import.meta.url)), '..', '..');
const binary = path.join(repoRoot, 'target', 'debug', process.platform === 'win32' ? 'mimicway.exe' : 'mimicway');
const traces = process.env.SYSCALL_TRACES;

export async function freePort() {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  server.close();
  await once(server, 'close');
  return port;
}

async function waitForHealth(baseUrl, timeoutMs = 15000) {
  const start = Date.now();
  let lastError;
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(`${baseUrl}/api/health`);
      if (res.ok) return;
    } catch (e) {
      lastError = e;
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Mimicway (instance started by this spec) did not start in time on ${baseUrl}: ${lastError}`);
}

/** An instance on a port and an empty data directory of its own: its address, and `stop`, which leaves nothing. */
export async function startInstance(settings = {}, port = undefined) {
  port ??= await freePort();
  const dataDir = mkdtempSync(path.join(tmpdir(), 'mimicway-e2e-own-'));
  let command = [binary];
  if (traces) {
    mkdirSync(traces, { recursive: true });
    command = [path.join(repoRoot, 'scripts', 'traced.sh'), mkdtempSync(path.join(traces, 'own-')), binary];
  }
  const child = spawn(command[0], command.slice(1), {
    cwd: repoRoot,
    env: {
      ...process.env,
      AUTH_ENABLED: 'false',
      ...settings,
      PORT: String(port),
      BIND_ADDRESS: '127.0.0.1',
      STATIC_DIR: path.join(repoRoot, 'frontend', 'dist'),
      DATA_PATH: dataDir,
    },
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) {
      const exited = once(child, 'exit');
      child.kill();
      await exited;
    }
    rmSync(dataDir, { recursive: true, force: true });
  };
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    await waitForHealth(baseUrl);
  } catch (e) {
    await stop();
    throw e;
  }
  return { baseUrl, stop };
}
