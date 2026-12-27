#!/usr/bin/env node
// The weight of Mimicway, held to budgets: each feature adds a little, and nobody sees the sum grow. Only what gives
// the same figure on every run has a budget; time has none, its growth is judged by the scale test
// (decisions/0002-performance-is-judged-by-growth.md).
//
// The CI fails above a budget, and also when a measure falls more than SLACK under it: the budget is then lowered, or
// the room left would hide the next growth. Raise one only with a line in CHANGELOG.md that says what the user gets for
// it, or the security update that needs it.
//
// Usage:
//   node scripts/budgets.mjs interface                    what a browser downloads at first load (after npm run build)
//   node scripts/budgets.mjs binary <target> <file>       the release binary of a target
//   node scripts/budgets.mjs image <bytes>                everything the image holds
//   node scripts/budgets.mjs instance <pid> <address>     an instance just started, on Linux: its memory and its
//                                                         wake-ups at rest, then the reference calls. The caller caps
//                                                         its memory at 32 MiB, what the Kubernetes manifests request.
//
// What it does not see: a cost that depends on the use (many rules, large bodies, a full request log of large
// exchanges); the memory of a binary on macOS or Windows; and a file of the interface loaded later than the first
// screen, other than the catalogue of the other languages, counted here.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { Agent, request } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');

/** How far under its budget a measure in bytes may stay: 1 % more is then over the budget, wherever it starts from. */
export const SLACK = 0.0099;

export const BUDGETS = {
  // Bytes, compressed as they are sent.
  interface: 142_500,
  // Bytes of the release binary, by target: those .github/workflows/release.yml builds. Each is the measure and
  // half a percent, room for corrections.
  binary: {
    'x86_64-unknown-linux-musl': 16_700_000,
    'aarch64-unknown-linux-musl': 13_780_000,
    'x86_64-apple-darwin': 15_580_000,
    'aarch64-apple-darwin': 13_990_000,
    'x86_64-pc-windows-msvc': 17_340_000,
  },
  // Bytes of every file of the image. Its layers are compressed on the way: a pull costs less.
  image: 16_700_000,
  // The memory an instance holds for itself at rest, in KiB (RssAnon). The rest of its resident memory is pages of the
  // binary, weighed above, that the system takes back when it needs room and counts differently from one file to the
  // next (9 to 11 MiB for the same code). It moves by 1 % from one start to the next, and with the number of
  // processors, one thread each: hence a margin of its own.
  atRestKib: 1_440,
};
export const AT_REST_MARGIN = 0.1;

/** The verdict of a measure that is the same on every run. */
export function judge(measure, budget) {
  if (budget === undefined) return `${measure}, and no budget: write it in BUDGETS`;
  if (measure > budget) return `${measure} for a budget of ${budget}: over by ${percent(measure / budget - 1)}`;
  if (measure <= budget * (1 - SLACK)) {
    return `${measure} for a budget of ${budget}: lower the budget to ${measure}, or it would hide the next growth`;
  }
  return null;
}

const percent = (share) => `${(share * 100).toFixed(2)} %`;

/** The bytes of what the first load asks for: the page, and each script and style, compressed when it has a copy. */
export function interfaceBytes(dist) {
  const sent = (file) => statSync(existsSync(`${file}.gz`) ? `${file}.gz` : file).size;
  const assets = readdirSync(path.join(dist, 'assets')).filter((name) => /\.(js|css)$/.test(name));
  if (assets.length === 0) throw new Error(`no script or style in ${dist}/assets: run npm run build`);
  return [path.join(dist, 'index.html'), ...assets.map((name) => path.join(dist, 'assets', name))]
    .map(sent)
    .reduce((sum, bytes) => sum + bytes, 0);
}

/** A field of /proc/<pid>/status, in KiB. */
export function kib(status, field) {
  const match = new RegExp(`^${field}:\\s+(\\d+) kB$`, 'm').exec(status);
  if (!match) throw new Error(`${field} is not in the status of the process`);
  return Number(match[1]);
}

/** How many times the threads of a process were given a processor, since it started. */
export function switches(statuses) {
  return statuses
    .flatMap((status) => [...status.matchAll(/ctxt_switches:\s+(\d+)$/gm)])
    .reduce((sum, [, count]) => sum + Number(count), 0);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function call(address, agent, { method = 'GET', at, body }) {
  return new Promise((resolve, reject) => {
    const headers = body ? { 'content-type': 'application/json' } : {};
    const req = request(`${address}${at}`, { method, agent, headers }, (res) => {
      const chunks = [];
      res.on('data', (chunk) => chunks.push(chunk));
      res.on('error', reject);
      res.on('end', () =>
        resolve({
          status: res.statusCode,
          text: Buffer.concat(chunks).toString(),
        }),
      );
    });
    req.on('error', reject);
    req.end(body && JSON.stringify(body));
  });
}

const REFERENCE_CALLS = 5000;
const CONNECTIONS = 10;

/** One mock with the default settings, called REFERENCE_CALLS times. */
async function referenceCalls(address) {
  const agent = new Agent({ keepAlive: true, maxSockets: CONNECTIONS });
  const rule = {
    name: 'answer',
    method: 'GET',
    sub_path: null,
    action: 'mock',
    script: null,
    conditions: { all_of: [], any_of: [] },
    response: {
      status: 200,
      headers: [['content-type', 'application/json']],
      body: [{ type: 'Literal', value: '{"status":"ok"}' }],
      chaos: null,
    },
  };
  const service = {
    name: 'footprint',
    listen_path: '/v1/*',
    real_target_url: 'http://backend.invalid',
    is_mocked: true,
    rewrite_directory_urls: false,
    group_name: null,
    wsdl_mode: 'auto',
    rules: [rule],
  };
  const created = await call(address, agent, {
    method: 'POST',
    at: '/api/services',
    body: service,
  });
  if (created.status !== 201) throw new Error(`the mock was refused: ${created.status} ${created.text}`);
  let left = REFERENCE_CALLS;
  const client = async () => {
    while (left-- > 0) {
      const { status, text } = await call(address, agent, {
        at: '/footprint/v1/orders',
      });
      if (status !== 200 || text !== '{"status":"ok"}') throw new Error(`a call was answered ${status} ${text}`);
    }
  };
  await Promise.all(Array.from({ length: CONNECTIONS }, client));
  agent.destroy();
}

async function instance(pid, address) {
  const status = () => readFileSync(`/proc/${pid}/status`, 'utf8');
  const threads = () =>
    readdirSync(`/proc/${pid}/task`).map((tid) => readFileSync(`/proc/${pid}/task/${tid}/status`, 'utf8'));
  const problems = [];
  await sleep(2000);
  const atRest = kib(status(), 'RssAnon');
  const allowed = Math.round(BUDGETS.atRestKib * (1 + AT_REST_MARGIN));
  console.log(`At rest: ${atRest} KiB, for ${BUDGETS.atRestKib} KiB and a margin of ${percent(AT_REST_MARGIN)}.`);
  if (atRest > allowed) problems.push(`the memory at rest is ${atRest} KiB, over ${allowed} KiB`);
  if (atRest < BUDGETS.atRestKib * (1 - AT_REST_MARGIN)) problems.push(`lower the memory at rest to ${atRest} KiB`);

  const before = switches(threads());
  await sleep(60_000);
  const wakeUps = switches(threads()) - before;
  console.log(`At rest: ${wakeUps} wake-ups in a minute, for none.`);
  if (wakeUps !== 0) problems.push(`${wakeUps} wake-ups in a minute at rest: a timer or a poll was added`);

  try {
    await referenceCalls(address);
    const held = kib(status(), 'RssAnon');
    console.log(
      `${REFERENCE_CALLS} calls answered; it holds ${held} KiB, ${kib(status(), 'VmHWM')} KiB at most with the binary.`,
    );
  } catch (error) {
    problems.push(`the reference calls failed (out of memory?): ${error.message}`);
  }
  return problems;
}

async function main([what, ...args]) {
  const one = (label, measure, budget) => {
    console.log(`${label}: ${measure} bytes, for a budget of ${budget ?? 'none'}.`);
    return [judge(measure, budget)].filter(Boolean);
  };
  if (what === 'interface')
    return one('Interface', interfaceBytes(path.join(ROOT, 'frontend', 'dist')), BUDGETS.interface);
  if (what === 'binary') return one(args[0], statSync(args[1]).size, BUDGETS.binary[args[0]]);
  if (what === 'image') return one('Image', Number(args[0]), BUDGETS.image);
  if (what === 'instance') return instance(Number(args[0]), args[1]);
  throw new Error('usage: budgets.mjs interface | binary <target> <file> | image <bytes> | instance <pid> <address>');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const problems = await main(process.argv.slice(2));
  for (const problem of problems) console.error(`${problem} (scripts/budgets.mjs says when to change a budget).`);
  process.exitCode = problems.length > 0 ? 1 : 0;
}
