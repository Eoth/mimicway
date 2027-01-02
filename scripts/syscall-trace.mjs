#!/usr/bin/env node
// Judges what Mimicway did while the end-to-end suite used it, from the system calls recorded by scripts/traced.sh:
// it wrote under its data directory only, listened on its address only, connected to the targets of its services (and
// its identity provider) only, and started no program. Anything the rules below do not name is a finding, an unknown call included.
//
//   node scripts/syscall-trace.mjs <trace directory>...
//
// The targets are not listed here: they are read from the configurations the server wrote during the run, which the
// trace holds. A name is judged on the DNS questions sent (it must be the host of a target), an address on the
// connection (it must be a target written as an address, or `localhost`, with its port). The targets of the suite are
// addresses of this machine and names that resolve nowhere; a connection to an address some name resolved to would be a
// finding.
//
// An empty trace proves nothing: the listening address must have been bound and the configuration written, by a trace
// whose every thread was followed to its end. A server whose mocks are files (MOCKS_DIR) is held to the reverse: it
// writes no configuration, and no target is known of it, so that any connection is a finding.
//
// Not seen: other systems than Linux; what the suite does not reach (Kafka, raw TCP mocks, the settings it does not
// change, a provider whose endpoints are on another host than itself); what the process reads; what it answers to those who call it; the standard output and error, which
// belong to whoever starts it.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { setTimeout } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

// The one local service the C library asks before the DNS: absent wherever the suite runs, and a finding where it
// answers, since the names it is given are not in the trace.
const NAME_CACHE = '/var/run/nscd/socket';

// The value of a string as strace prints it, with C escapes, as bytes.
export function unescape(text) {
  const bytes = [];
  const named = { n: 10, t: 9, r: 13, v: 11, f: 12, a: 7, b: 8 };
  for (let i = 0; i < text.length; i++) {
    if (text[i] !== '\\') {
      bytes.push(...Buffer.from(text[i]));
      continue;
    }
    const octal = /^[0-7]{1,3}/.exec(text.slice(i + 1, i + 4));
    if (octal) {
      bytes.push(parseInt(octal[0], 8));
      i += octal[0].length;
    } else {
      i++;
      bytes.push(named[text[i]] ?? text.charCodeAt(i));
    }
  }
  return Buffer.from(bytes);
}

const STRING = /"((?:[^"\\]|\\.)*)"/g;
const strings = (text) => [...text.matchAll(STRING)].map((match) => unescape(match[1]));

// The questions of a DNS message, or null when it is not one.
export function dnsNames(message) {
  if (message.length < 17) return null;
  const questions = message.readUInt16BE(4);
  const names = [];
  let at = 12;
  for (let q = 0; q < questions; q++) {
    const labels = [];
    while (at < message.length && message[at] !== 0) {
      const length = message[at];
      if (length > 63 || at + 1 + length > message.length) return null;
      labels.push(message.toString('latin1', at + 1, at + 1 + length));
      at += 1 + length;
    }
    at += 5;
    if (at > message.length) return null;
    names.push(labels.join('.').toLowerCase());
  }
  return names.length > 0 ? names : null;
}

function hostAndPort(address) {
  const url = new URL(address);
  const port = Number(url.port || (url.protocol === 'https:' ? 443 : 80));
  return { host: url.hostname.replace(/^\[|\]$/g, '').toLowerCase(), port };
}

// The hosts and ports of the targets in a configuration file, as Mimicway writes it: one `real_target_url` per service,
// two spaces in, and the address of each callback, in a response or in that of a scenario. A line further in belongs to a
// text, a response body for instance. A callback whose address the request gives is no target: the suite sends such a
// request the address that another callback has.
export function targetsOf(yaml) {
  const targets = [];
  for (const [, scalar] of yaml.matchAll(/^(?: {2}real_target_url| {6}(?: {2})?- url): (.+)$/gm)) {
    const text = scalar.startsWith("'") ? scalar.slice(1, -1).replaceAll("''", "'") : scalar.replace(/^"|"$/g, '');
    if (!URL.canParse(text)) continue;
    targets.push(hostAndPort(text));
  }
  return targets;
}

const LOCALHOST = ['127.0.0.1', '::1'];

// The address of a socket call: `{ family, address, port }`, `address` being the path of a local socket.
function socketAddress(args) {
  const family = /sa_family=(AF_\w+)/.exec(args)?.[1];
  const port = Number(/sin6?_port=htons\((\d+)\)/.exec(args)?.[1]);
  const address =
    /sin_addr=inet_addr\("([^"]+)"\)/.exec(args)?.[1] ??
    /inet_pton\(AF_INET6, "([^"]+)"/.exec(args)?.[1].replace(/^::ffff:(?=\d+\.)/, '') ??
    /sun_path="([^"]*)"/.exec(args)?.[1];
  return { family, address, port };
}

const PATH_CALLS = new Set(
  (
    'creat rename renameat renameat2 link linkat unlink unlinkat mkdir mkdirat rmdir truncate chmod ' +
    'fchmodat fchmodat2 utimensat utimes utime futimesat'
  ).split(' '),
);
const EXITED = /^\+\+\+ exited with \d+ \+\+\+$/;
const OPEN_CALLS = new Set(['open', 'openat', 'openat2']);
const WRITES = /\bO_(WRONLY|RDWR|CREAT|TRUNC|APPEND|TMPFILE)\b/;

// The findings of a trace: `threads` maps a file name to its text; `resolvers` are the machine's DNS servers.
export function judge({ threads, cwd = '/', data, listen, provider, mocks, resolvers, search = [] }) {
  const findings = new Set();
  const connections = [];
  const names = [];
  const targets = provider ? [hostAndPort(provider)] : [];
  let programs = 0;
  let bound = false;
  let configured = false;
  const inside = (file) => file === data || file.startsWith(`${data}/`);
  // What a server whose mocks are files leaves as it is: them, and the configuration it had without them.
  const ofMocks = (file) =>
    file === mocks || file.startsWith(`${mocks}/`) || /^\/(\.?mock-config\.|backups)/.test(file.slice(data.length));

  for (const [thread, text] of Object.entries(threads)) {
    const lines = text.split('\n').filter((line) => line !== '');
    if (!EXITED.test(lines.at(-1) ?? '')) {
      findings.add(`the trace of ${thread} stops before the end of the thread: what it did next is not known`);
    }
    // The connections to a DNS server, each with the line that opened it until a question is read from it.
    const asking = new Map();
    const unread = (socket) => {
      if (asking.get(socket)) findings.add(`a DNS question that could not be read: ${asking.get(socket)}`);
      asking.delete(socket);
    };
    const asks = (socket, messages, shown) => {
      const asked = messages.map(dnsNames);
      if (asked.length === 0 || asked.includes(null)) {
        asking.set(socket, shown);
        unread(socket);
      } else {
        names.push(...asked.flat().map((host) => ({ host, shown })));
        asking.set(socket, null);
      }
    };
    const addressed = new Set();
    for (const line of lines) {
      const shown = line.length > 300 ? `${line.slice(0, 300)}…` : line;
      if (/^\+\+\+ /.test(line)) continue;
      const call = /^(\w+)\((.*)$/s.exec(line);
      if (!call) {
        findings.add(`a line that could not be read: ${shown}`);
        continue;
      }
      const [, name, rest] = call;
      // The descriptor with the socket behind it: its number alone is given again once closed.
      const socket = /^\d+<[^>]*>/.exec(rest)?.[0];

      if (name === 'execve') {
        programs += 1;
        if (programs > 1) findings.add(`a program started: ${shown}`);
      } else if (name === 'clone' || name === 'clone3') {
        if (!rest.includes('CLONE_THREAD')) findings.add(`a process started: ${shown}`);
      } else if (OPEN_CALLS.has(name) || PATH_CALLS.has(name)) {
        if (OPEN_CALLS.has(name) && !WRITES.test(rest.replaceAll(STRING, ''))) continue;
        // A relative name starts from the directory strace shows before it.
        const from = /^\w+<([^>]*)>/.exec(rest)?.[1] ?? cwd;
        const files = strings(rest).map((file) => path.resolve(from, file.toString()));
        if (files.length === 0 || !files.every(inside)) {
          findings.add(`a file changed outside ${data}: ${shown}`);
        }
        if (mocks && files.some((file) => ofMocks(file)))
          findings.add(`the mocks, or a configuration, changed: ${shown}`);
        if (name.startsWith('rename') && files.at(-1) === `${data}/mock-config.yaml`)
          configured ||= rest.endsWith(' = 0');
      } else if ((name === 'write' || name === 'writev') && asking.has(socket)) {
        // Over TCP, the length of the question comes first.
        asks(socket, [Buffer.concat(strings(rest)).subarray(2)], shown);
      } else if (name === 'write' || name === 'writev') {
        const file = /^(\d+)<([^>]*)>/.exec(rest);
        if (file?.[2].startsWith(`${data}/`)) {
          for (const written of strings(rest)) targets.push(...targetsOf(written.toString()));
        } else if (file?.[2].startsWith('/') && Number(file[1]) > 2) {
          findings.add(`a file written outside ${data}: ${shown}`);
        }
      } else if (name === 'bind') {
        const { family, address, port } = socketAddress(rest);
        if (rest.endsWith(' = 0')) addressed.add(socket);
        if (`${address}:${port}` === listen) bound ||= rest.endsWith(' = 0');
        // The C library asks the kernel, over such a socket, which addresses this machine has.
        else if (family !== 'AF_NETLINK') findings.add(`another address listened on: ${shown}`);
      } else if (name === 'connect') {
        const { family, address, port } = socketAddress(rest);
        if (family === 'AF_UNSPEC') continue;
        unread(socket);
        if (family === 'AF_UNIX') {
          if (address !== NAME_CACHE || !/= -1 E/.test(rest)) findings.add(`a local socket: ${shown}`);
        } else if (family !== 'AF_INET' && family !== 'AF_INET6') {
          findings.add(`a connection of an unknown kind: ${shown}`);
        } else if (port === 53 && resolvers.includes(address)) {
          asking.set(socket, shown);
        } else if (port !== 0) {
          // Port 0: the C library orders the addresses of a name by the route to each, and sends nothing.
          connections.push({ address, port, shown });
        }
      } else if (['sendto', 'sendmsg', 'sendmmsg'].includes(name)) {
        const { family } = socketAddress(rest);
        if (family !== undefined && family !== 'AF_NETLINK') findings.add(`a datagram to an address: ${shown}`);
        if (asking.has(socket)) asks(socket, strings(rest), shown);
      } else if (name === 'listen') {
        // Without an address given first, Linux takes a port of its choice on every interface.
        if (!addressed.has(socket)) findings.add(`a port listened on without its address: ${shown}`);
      } else {
        findings.add(`a call the server has no use for: ${shown}`);
      }
    }
    for (const socket of [...asking.keys()]) unread(socket);
  }

  const hosts = new Set(targets.map((target) => target.host));
  for (const { host, shown } of names) {
    // The resolver may add a search domain of the machine to a name.
    const known = [...hosts].some(
      (target) =>
        ['', ...search.map((domain) => `.${domain}`)].includes(host.slice(target.length)) && host.startsWith(target),
    );
    if (!known) findings.add(`a name looked up that is no target's: ${host} (${shown})`);
  }
  for (const { address, port, shown } of connections) {
    const known = targets.some(
      (target) =>
        target.port === port &&
        (target.host === address || (target.host === 'localhost' && LOCALHOST.includes(address))),
    );
    if (!known) findings.add(`a connection to an address that is no target's: ${shown}`);
  }
  if (programs === 0) findings.add('the start of the server is not in the trace');
  if (!bound) findings.add(`the trace does not show the server listening on ${listen}: it proves nothing`);
  if (!mocks && !configured)
    findings.add(`the trace does not show the configuration written in ${data}: it proves nothing`);
  return {
    findings: [...findings],
    seen: {
      connections: connections.length,
      names: names.length,
      targets: hosts.size,
    },
  };
}

// The trace once every thread in it has ended: strace writes the last lines a moment after the server has exited. One
// that never ends is judged as it is, which is a finding.
async function finishedTrace(directory) {
  for (let attempt = 0; ; attempt++) {
    const files = readdirSync(directory).filter((file) => file.startsWith('thread.'));
    const threads = Object.fromEntries(files.map((file) => [file, readFileSync(path.join(directory, file), 'utf8')]));
    const ended = Object.values(threads).every((text) => EXITED.test(text.trimEnd().split('\n').at(-1)));
    if (ended || attempt === 40) return threads;
    await setTimeout(250);
  }
}

async function main(directories) {
  if (directories.length === 0) {
    console.error('Usage: node scripts/syscall-trace.mjs <trace directory>...');
    return 2;
  }
  const machine = readFileSync('/etc/resolv.conf', 'utf8');
  const resolvers = [...machine.matchAll(/^nameserver\s+(\S+)/gm)].map(([, ip]) => ip);
  const search = [...machine.matchAll(/^(?:search|domain)\s+(.+)$/gm)]
    .flatMap(([, domains]) => domains.trim().toLowerCase().split(/\s+/))
    .filter((domain) => domain !== '.');
  let failed = false;
  for (const directory of directories) {
    // Written by traced.sh, one `name=value` per line.
    const noted = readFileSync(path.join(directory, 'instance'), 'utf8').trimEnd().split('\n');
    const instance = Object.fromEntries(noted.map((line) => line.split(/=(.*)/s, 2)));
    const threads = await finishedTrace(directory);
    const { findings, seen } = judge({
      ...instance,
      threads,
      resolvers,
      search,
    });
    for (const finding of findings) {
      failed = true;
      console.error(process.env.GITHUB_ACTIONS ? `::error title=System-call trace::${finding}` : finding);
    }
    if (findings.length === 0) {
      console.log(
        `${instance.listen}, ${Object.keys(threads).length} threads: no program started, no file changed outside its ` +
          `data directory; ${seen.connections} connections and ${seen.names} names looked up, all of the ` +
          `${seen.targets} hosts it was given.`,
      );
    }
  }
  return failed ? 1 : 0;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exitCode = await main(process.argv.slice(2));
