// The files that rules answer with, in a configuration file: `files` holds the bytes of each in base64, under the SHA-256
// that the rules name it by (src/store/files.rs).
import { readFile, sendFile } from './api.js';
import { SaidError, say } from './i18n.svelte.js';

/** The files of these names that are on this server. */
export async function readFiles(names) {
  const files = {};
  for (const name of names) {
    const file = await readFile(name);
    if (file) files[name] = await toBase64(file);
  }
  return files;
}

function toBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result.slice(reader.result.indexOf(',') + 1));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

function fromBase64(text) {
  try {
    return new Blob([Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0))]);
  } catch {
    return null;
  }
}

/** Sends the files of these names, those that the configuration file holds, but the ones `isThere` says are there. */
export async function sendFiles(files, names, isThere = () => false) {
  for (const name of names) {
    if (!files || !Object.hasOwn(files, name) || (await isThere(name))) continue;
    const file = fromBase64(files[name]);
    const sent = file && (await sendFile(file));
    if (sent?.sha256 !== name) throw new SaidError(say('a file of the rules is damaged in the configuration file'));
  }
}
