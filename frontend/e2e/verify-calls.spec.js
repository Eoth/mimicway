// The example tests of docs/en/verify-calls.md, run as the page gives them with the helpers it tells to copy: they pass
// when the application made its call, and fail with the words of Mimicway when it did not. The tests of the helpers
// themselves (helpers/) run with them. What a check says of each call is judged by src/server/verify/tests.rs.
//
// What this does not see: the example with Testcontainers is only compiled here. The container job of the CI starts
// the image through the same class.
import { execFile } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { test, expect } from './fixtures.mjs';

const API = 'http://localhost:7342/api';
const run = promisify(execFile);
const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const read = (file) => readFileSync(path.join(ROOT, file), 'utf8');
const PACK = 'examples/payment-flow.json';
const pack = JSON.parse(read(PACK));

/** The blocks of the page in this language, the same in both languages of the page. */
function examples(language) {
  const [english, french] = ['en', 'fr'].map((page) =>
    [...read(`docs/${page}/verify-calls.md`).matchAll(/```(\w+)\n(.*?)```/gs)]
      .filter(([, name]) => name === language)
      .map(([, , code]) => code),
  );
  expect(french).toEqual(english);
  return english;
}

/** `text` with `from`, which must be there, replaced. */
function replaced(text, from, to) {
  expect(text).toContain(from);
  return text.replace(from, () => to);
}

test.beforeEach(async ({ request }) => {
  await request.delete(`${API}/config/reset`);
  expect((await request.put(`${API}/config`, { data: pack })).status()).toBe(200);
});

/** The output of a command, with its exit code. */
const outcome = (command) =>
  command.then(
    ({ stdout }) => ({ code: 0, said: stdout }),
    ({ code, stdout, stderr }) => ({ code, said: stdout + stderr }),
  );

const FOUND_NONE = 'Calls expected: exactly 1; found: 0. Nearest calls: POST /payments/payment (404).';

test('the JavaScript example passes under each runner, and fails with the reason when the call is not made', async () => {
  test.setTimeout(120_000);
  const [code] = examples('js');
  const dir = mkdtempSync(path.join(tmpdir(), 'mimicway-verify-'));
  cpSync(path.join(ROOT, PACK), path.join(dir, 'payment-flow.json'));
  cpSync(path.join(ROOT, 'helpers/js/mimicway.mjs'), path.join(dir, 'mimicway.mjs'));
  // Where the two other runners are.
  symlinkSync(path.join(ROOT, 'frontend/node_modules'), path.join(dir, 'node_modules'));
  writeFileSync(path.join(dir, 'package.json'), '{ "type": "module" }');
  // Without what tells a runner that it is run by another one.
  const own = ([name]) => !/^(NODE_|TEST_|PLAYWRIGHT_(?!BROWSERS)|VITEST|CI$|FORCE_COLOR)/.test(name);
  const env = { ...Object.fromEntries(Object.entries(process.env).filter(own)), NO_COLOR: '1' };
  const bin = (name) => path.join(ROOT, 'frontend/node_modules/.bin', name);

  const ofNode = code.split('\n')[0];
  const imports = Object.fromEntries(
    ['Vitest', 'Playwright'].map((runner) => {
      const line = (page) =>
        read(`docs/${page}/verify-calls.md`).match(new RegExp(`^- ${runner}\\s?: \`(.*)\`$`, 'm'))[1];
      expect(line('fr')).toBe(line('en'));
      return [runner, line('en')];
    }),
  );
  for (const [first, command] of [
    [ofNode, [process.execPath, '--test', 'payment.test.mjs']],
    [imports.Vitest, [bin('vitest'), 'run', '--root', dir]],
    [imports.Playwright, [bin('playwright'), 'test', '--reporter=line', 'payment.test.mjs']],
  ]) {
    const attempt = (source) => {
      writeFileSync(path.join(dir, 'payment.test.mjs'), replaced(source, ofNode, first));
      return outcome(run(command[0], command.slice(1), { cwd: dir, env }));
    };
    const right = await attempt(code);
    expect(right, right.said).toMatchObject({ code: 0 });
    expect(right.said).toMatch(/pass 1\b|\b1 passed/);
    const wrong = await attempt(replaced(code, '/payments/payments`', '/payments/payment`'));
    expect(wrong.code, first).not.toBe(0);
    expect(wrong.said, first).toContain(FOUND_NONE);
  }
});

test('the JavaScript helper loads, starts again and checks', async () => {
  const { NODE_TEST_CONTEXT: _, NODE_OPTIONS: __, ...env } = process.env;
  const judged = await outcome(
    run(process.execPath, ['--test', path.join(ROOT, 'helpers/js/mimicway.test.mjs')], { env }),
  );
  expect(judged.code, judged.said).toBe(0);
  expect(judged.said).toMatch(/pass [1-9]\d*\b/);
  expect(judged.said).toMatch(/fail 0\b/);
});

test('the Java helpers and their example pass, and it fails with the reason when the call is not made', async () => {
  test.setTimeout(240_000);
  const isThere = await outcome(run('mvn', ['--version']));
  test.skip(isThere.code !== 0 && !process.env.CI, 'no Maven here');
  const [code, container] = examples('java');
  const field = code.match(/^ {4}@RegisterExtension\n.*?;\n/ms)[0];
  const named = (source, name) => replaced(source, 'class PaymentTest', `class ${name}`);
  const dir = mkdtempSync(path.join(tmpdir(), 'mimicway-verify-'));
  const project = path.join(dir, 'helpers/java');
  cpSync(path.join(ROOT, 'helpers/java/pom.xml'), path.join(project, 'pom.xml'));
  cpSync(path.join(ROOT, 'helpers/java/src'), path.join(project, 'src'), { recursive: true });
  mkdirSync(path.join(dir, 'examples'));
  cpSync(path.join(ROOT, PACK), path.join(dir, PACK));
  const imported = 'import io.github.eoth.mimicway.MimicwayExtension;\n';
  const files = {
    PaymentTest: code,
    MissedTest: named(replaced(code, '"/payments/payments"))', '"/payments/payment"))'), 'MissedTest'),
    // Compiled, and not run: its name is not that of a test.
    InContainer: named(
      replaced(
        replaced(code, field, container),
        imported,
        `import io.github.eoth.mimicway.MimicwayContainer;\n${imported}`,
      ),
      'InContainer',
    ),
  };
  for (const [name, source] of Object.entries(files)) {
    writeFileSync(path.join(project, 'src/test/java', `${name}.java`), source);
  }
  const options = ['--batch-mode', '--no-transfer-progress', '--strict-checksums'];
  const judged = await outcome(run('mvn', [...options, 'test'], { cwd: project, maxBuffer: 1 << 26 }));
  expect(judged.said).toMatch(
    /Tests run: [1-9]\d*, Failures: 0, Errors: 0, Skipped: 0.* in io\.github\.eoth\.mimicway\.MimicwayTest/,
  );
  expect(judged.said).toMatch(/Tests run: 1, Failures: 0, Errors: 0, Skipped: 0.* in PaymentTest/);
  expect(judged.said).toMatch(/Tests run: 1, Failures: 1, Errors: 0, Skipped: 0.* in MissedTest/);
  expect(judged.said).toContain(FOUND_NONE);
});

test('a check reads each call right after its answer, and refuses what it cannot understand', async ({ request }) => {
  const verify = (data) => request.post(`${API}/verify`, { data });
  for (let made = 1; made <= 5; made++) {
    await request.post('http://localhost:7342/payments/payments', { data: { amount: made } });
    const verdict = await (await verify({ service: 'payments', path: '/payments/*', count: made })).json();
    expect(verdict).toMatchObject({ verified: true, found: made, undecided: 0, dropped: 0 });
    expect(verdict.calls[0]).toMatchObject({ method: 'POST', path: '/payments/payments', status: 201 });
  }
  for (const [check, status] of [
    [{ service: 'payment', count: 0 }, 400],
    [{ path: 'payments/payments', count: 0 }, 400],
    [{ cuont: 0 }, 422],
  ]) {
    const refused = await verify(check);
    expect(refused.status(), JSON.stringify(check)).toBe(status);
    expect((await refused.json()).error).not.toBe('');
  }
  const french = await request.post(`${API}/verify`, { data: { count: 9 }, headers: { 'Accept-Language': 'fr' } });
  expect((await french.json()).message).toMatch(/^Appels attendus\s: exactement 9\s; trouvés\s: 5\.$/);
});
