// The files of an API description, as the server reads them: their text, and which of its two readers takes them.
import { readOpenApi, readWsdl } from './api.js';
import { SaidError, say } from './i18n.svelte.js';

const isXml = (text) => text.trimStart().startsWith('<');

/** The text of a file. XML says its own encoding, which old WSDL documents use; everything else is UTF-8. */
export async function readText(file) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const start = String.fromCharCode(...bytes.slice(0, 200));
  const wide = { '\xff\xfe': 'utf-16le', '\xfe\xff': 'utf-16be', '<\0': 'utf-16le', '\0<': 'utf-16be' }[
    start.slice(0, 2)
  ];
  const declared = /^\s*<\?xml[^>]*?\sencoding\s*=\s*["']([\w.:-]+)["']/.exec(start)?.[1];
  // Read a byte at a time, the declaration is no UTF-16: a program wrote its text in another encoding than it says.
  const said = /^utf-?16/i.test(declared) ? undefined : declared;
  let decoder;
  try {
    decoder = new TextDecoder(wide ?? said ?? 'utf-8');
  } catch {
    // An encoding this browser does not know: the server says what it cannot read.
    decoder = new TextDecoder();
  }
  return decoder.decode(bytes);
}

/** The draft the server makes of files (`{ name, text }`): a WSDL with what it imports, or one OpenAPI document. */
export async function readDescription(files) {
  if (files.some(({ text }) => isXml(text))) return readWsdl(files);
  if (files.length > 1) throw new SaidError(say('An OpenAPI or Swagger document is read alone: choose one file.'));
  return readOpenApi(files[0].text);
}
