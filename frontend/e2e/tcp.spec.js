import { once } from 'node:events';
import { connect } from 'node:net';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot, DOCS_SCREENSHOTS_ENABLED } from './docs-screenshot.js';

const API = 'http://localhost:7342/api';
const NAME = 'payment-terminal';

// These tests run against a server built with `--features tcp-mock` only (otherwise /api/tcp/* answers 404): the CI
// builds one for them, next to the Kafka specs. The mocks are made in the screen and proved on their port, by a plain
// socket: what the screen shows says nothing of the bytes a client gets.

// What a client gets for `message`: every byte until the server closes the connection.
async function exchange(port, message) {
  const socket = connect(port, '127.0.0.1');
  const received = [];
  socket.on('data', (chunk) => received.push(chunk));
  await once(socket, 'connect');
  socket.write(message);
  await once(socket, 'close');
  return Buffer.concat(received);
}

// Port 0 lets the system choose: a port picked here could be taken before the server listens on it. The images show
// the port a reader would type.
const typedPort = DOCS_SCREENSHOTS_ENABLED ? '9000' : '0';

async function shownPort(page) {
  const text = await page.getByTestId(`tcp-manager-port-${NAME}`).textContent();
  expect(text).toMatch(/^:[1-9]\d*$/);
  return Number(text.slice(1));
}

async function openTcpScreen(page) {
  await page.goto('/');
  await page.getByTestId('app-nav-tcp-button').click();
  await expect(page.getByRole('heading', { name: 'Raw TCP mock' })).toBeVisible();
}

test.describe('Raw TCP mocks, made in the screen and called on their port', () => {
  test.beforeEach(async ({ request }) => {
    const res = await request.get(`${API}/tcp/services`);
    test.skip(!res.ok(), 'backend not built with --features tcp-mock');
    // A reset of the configuration leaves the TCP mocks, kept in a file of their own.
    for (const { name } of await res.json()) await request.delete(`${API}/tcp/services/${name}`);
  });

  test('a mock answers by text and by bytes, then follows its changes and its deletion', async ({ page, request }) => {
    await openTcpScreen(page);
    await expect(page.getByTestId('tcp-manager-empty-message')).toBeVisible();

    await page.getByTestId('tcp-manager-add-button').click();
    await page.getByTestId('tcp-manager-form-name-input').fill(NAME);
    await page.getByTestId('tcp-manager-form-port-input').fill(typedPort);
    await page.getByTestId('tcp-manager-rule-0-name-input').fill('heartbeat');
    await page.getByTestId('tcp-manager-rule-0-matcher-type-select').selectOption('Prefix');
    await page.getByTestId('tcp-manager-rule-0-matcher-value-input').fill('PING');
    await page.getByTestId('tcp-manager-rule-0-response-value-input').fill('PONG');
    await docsScreenshot(page, 'tcp-mock-form.png', '[data-testid="tcp-manager-rule-0"]');

    await page.getByTestId('tcp-manager-add-rule-button').click();
    await page.getByTestId('tcp-manager-rule-1-name-input').fill('handshake');
    await page.getByTestId('tcp-manager-rule-1-matcher-type-select').selectOption('Prefix');
    await page.getByTestId('tcp-manager-rule-1-matcher-mode-select').selectOption('hex');
    await page.getByTestId('tcp-manager-rule-1-matcher-value-input').fill('0200ff');
    await page.getByTestId('tcp-manager-rule-1-response-mode-select').selectOption('hex');
    await page.getByTestId('tcp-manager-rule-1-response-value-input').fill('021000fe');
    await page.getByTestId('tcp-manager-form-save-button').click();

    const card = page.getByTestId(`tcp-manager-item-${NAME}`);
    await expect(card).toContainText('Listening');
    await expect(card).toContainText('2 rules');
    const port = await shownPort(page);
    expect((await exchange(port, 'PING 42')).toString()).toBe('PONG');
    expect((await exchange(port, Buffer.from('0200ff17', 'hex'))).toString('hex')).toBe('021000fe');
    expect(await exchange(port, 'HELLO')).toHaveLength(0);

    await expect(page.getByTestId('notification')).toBeHidden({ timeout: 10000 });
    await docsScreenshot(page, 'tcp-mock-list.png', `[data-testid="tcp-manager-item-${NAME}"]`);

    // Opened again, the form gives back what was typed: text as text, bytes as hexadecimal.
    await page.getByTestId(`tcp-manager-edit-button-${NAME}`).click();
    await expect(page.getByTestId('tcp-manager-rule-0-matcher-value-input')).toHaveValue('PING');
    await expect(page.getByTestId('tcp-manager-rule-1-matcher-value-input')).toHaveValue('0200ff');
    await page.getByTestId('tcp-manager-rule-0-response-value-input').fill('PONG v2');
    await page.getByTestId('tcp-manager-form-save-button').click();
    await expect(card).toContainText('Listening');
    const portAfterChange = await shownPort(page);
    expect((await exchange(portAfterChange, 'PING')).toString()).toBe('PONG v2');

    await page.getByTestId(`tcp-manager-delete-button-${NAME}`).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await expect(page.getByTestId('tcp-manager-empty-message')).toBeVisible();
    expect(await (await request.get(`${API}/tcp/services`)).json()).toEqual([]);
    await expect(exchange(portAfterChange, 'PING')).rejects.toThrow(/ECONNREFUSED/);
  });

  test('a port already taken is said in the list', async ({ page }) => {
    await openTcpScreen(page);
    await page.getByTestId('tcp-manager-add-button').click();
    await page.getByTestId('tcp-manager-form-name-input').fill(NAME);
    // The port of Mimicway itself, taken for sure.
    await page.getByTestId('tcp-manager-form-port-input').fill('7342');
    await page.getByTestId('tcp-manager-rule-0-name-input').fill('anything');
    await page.getByTestId('tcp-manager-form-save-button').click();

    const card = page.getByTestId(`tcp-manager-item-${NAME}`);
    await expect(card).toContainText(':7342');
    await expect(card).toContainText('Bind failed');
  });
});
