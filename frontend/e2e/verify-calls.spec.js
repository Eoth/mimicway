// The two tests of docs/en/verify-calls.md, run as the page gives them: they pass when the application made its call,
// and fail with the words of Mimicway when it did not. What a check says of each call is judged by
// src/server/verify/tests.rs.
//
// JUnit itself is not here: the Java test is compiled against the three names it uses, written below, which a wrong
// import or signature would not match either.
import { execFile } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';
import { test, expect } from './fixtures.mjs';

const API = 'http://localhost:7342/api';
const run = promisify(execFile);
const read = (file) => readFileSync(new URL(`../../${file}`, import.meta.url), 'utf8');
const pack = JSON.parse(read('examples/payment-flow.json'));

/** The only block of the page in this language. */
function example(language, page = 'docs/en/verify-calls.md') {
  const blocks = [...read(page).matchAll(/```(\w+)\n(.*?)```/gs)].filter(([, name]) => name === language);
  expect(blocks).toHaveLength(1);
  return blocks[0][2];
}

const JUNIT = {
  'org/junit/jupiter/api/Test.java': `package org.junit.jupiter.api;
    @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME) public @interface Test {}`,
  'org/junit/jupiter/api/BeforeEach.java': `package org.junit.jupiter.api;
    @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME) public @interface BeforeEach {}`,
  'org/junit/jupiter/api/Assertions.java': `package org.junit.jupiter.api;
    public class Assertions {
      public static void assertTrue(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
      }
    }`,
  'Launcher.java': `import org.junit.jupiter.api.*;
    class Launcher {
      public static void main(String[] args) throws Exception {
        int run = 0;
        for (var test : PaymentTest.class.getDeclaredMethods()) {
          if (!test.isAnnotationPresent(Test.class)) continue;
          var instance = new PaymentTest();
          for (var before : PaymentTest.class.getDeclaredMethods())
            if (before.isAnnotationPresent(BeforeEach.class)) before.invoke(instance);
          test.invoke(instance);
          run++;
        }
        System.out.println("tests run: " + run);
      }
    }`,
};

test.beforeEach(async ({ request }) => {
  await request.delete(`${API}/config/reset`);
  expect((await request.put(`${API}/config`, { data: pack })).status()).toBe(200);
});

/** The output of the example, with the exit code. */
const outcome = (command) =>
  command.then(
    ({ stdout }) => ({ code: 0, said: stdout }),
    ({ code, stdout, stderr }) => ({ code, said: stdout + stderr }),
  );

const FOUND_NONE = 'Calls expected: exactly 1; found: 0. Nearest calls: POST /payments/payment (404).';

test('the JavaScript example passes, and fails with the reason when the call is not made', async () => {
  const code = example('js');
  expect(example('js', 'docs/fr/verify-calls.md')).toBe(code);
  const dir = mkdtempSync(path.join(tmpdir(), 'mimicway-verify-'));
  const attempt = (source) => {
    const file = path.join(dir, 'payment.test.mjs');
    writeFileSync(file, source);
    // Without what tells a runner that it is run by another one.
    const { NODE_TEST_CONTEXT: _, NODE_OPTIONS: __, ...env } = process.env;
    return outcome(run(process.execPath, ['--test', file], { env }));
  };
  const right = await attempt(code);
  expect(right.said).toMatch(/pass 1\b/);
  expect(right.code).toBe(0);

  const missed = code.replace("send('POST', '/payments/payments', {", "send('POST', '/payments/payment', {");
  expect(missed).not.toBe(code);
  const wrong = await attempt(missed);
  expect(wrong.code).not.toBe(0);
  expect(wrong.said).toContain(FOUND_NONE);
});

test('the Java example passes, and fails with the reason when the call is not made', async () => {
  test.setTimeout(90_000);
  const code = example('java');
  expect(example('java', 'docs/fr/verify-calls.md')).toBe(code);
  const isThere = await outcome(run('javac', ['-version']));
  test.skip(isThere.code !== 0 && !process.env.CI, 'no Java compiler here');
  const attempt = async (source) => {
    const dir = mkdtempSync(path.join(tmpdir(), 'mimicway-verify-'));
    const files = { ...JUNIT, 'PaymentTest.java': source };
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(path.dirname(path.join(dir, name)), { recursive: true });
      writeFileSync(path.join(dir, name), text);
    }
    await run('javac', ['--release', '17', '-Xlint:all', '-Werror', ...Object.keys(files)], { cwd: dir });
    return outcome(run('java', ['-cp', dir, 'Launcher']));
  };
  const right = await attempt(code);
  expect(right).toEqual({ code: 0, said: 'tests run: 1\n' });

  const missed = code.replace('"/payments/payments", "{', '"/payments/payment", "{');
  expect(missed).not.toBe(code);
  const wrong = await attempt(missed);
  expect(wrong.code).not.toBe(0);
  expect(wrong.said).toContain(FOUND_NONE);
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
