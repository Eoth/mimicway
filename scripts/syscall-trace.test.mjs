// Tests of the judge of the system-call trace (syscall-trace.mjs), on lines strace wrote while the real server ran: a
// sound trace has no finding, and each deviation, added to it alone, is one.
// Run with: node --test scripts/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dnsNames, judge, targetsOf, unescape } from './syscall-trace.mjs';

const END = '+++ exited with 0 +++';
const CONFIG =
  'services:\\n- name: a\\n  real_target_url: http://127.0.0.1:9\\n- name: b\\n  real_target_url: http://backend.invalid:8080\\n- name: c\\n  real_target_url: http://localhost:4000/x\\n';
const question = (host) =>
  `"'\\260\\1 \\0\\1\\0\\0\\0\\0\\0\\1${host
    .split('.')
    .map((label) => `\\${label.length.toString(8).padStart(3, '0')}${label}`)
    .join('')}\\0\\0\\1\\0\\1\\0\\0)\\4\\260\\0\\0\\0\\0\\0\\0"`;
const connectTo = (address, port) =>
  `connect(11<socket:[5]>, {sa_family=AF_INET, sin_port=htons(${port}), sin_addr=inet_addr("${address}")}, 16) = -1 EINPROGRESS (Operation now in progress)`;
const lookup = (host) => [
  connectTo('127.0.0.53', 53),
  `sendmmsg(11<socket:[5]>, [{msg_hdr={msg_name=NULL, msg_namelen=0, msg_iov=[{iov_base=${question(host)}, iov_len=44}], msg_iovlen=1, msg_controllen=0, msg_flags=0}, msg_len=44}], 1, MSG_NOSIGNAL) = 1`,
];

const MAIN = [
  'execve("./target/debug/mimicway", ["./target/debug/mimicway"], 0x7ffc3e3706e0 /* 90 vars */) = 0',
  'openat(AT_FDCWD</work>, "/etc/ld.so.cache", O_RDONLY|O_CLOEXEC) = 3</etc/ld.so.cache>',
  'clone3({flags=CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD|CLONE_SYSVSEM, child_tid=0x7f, exit_signal=0} => {parent_tid=[2]}, 88) = 2',
  'mkdir("/data", 0777) = -1 EEXIST (File exists)',
  'openat(AT_FDCWD</work>, "/data/.mock-config.yaml.tmp", O_WRONLY|O_CREAT|O_TRUNC|O_CLOEXEC, 0666) = 9</data/.mock-config.yaml.tmp>',
  `write(9</data/.mock-config.yaml.tmp>, "${CONFIG}", 24) = 24`,
  'rename("/data/.mock-config.yaml.tmp", "/data/mock-config.yaml") = 0',
  'bind(9<socket:[1]>, {sa_family=AF_INET, sin_port=htons(7342), sin_addr=inet_addr("127.0.0.1")}, 16) = 0',
  'listen(9<socket:[1]>, 128) = 0',
  'write(1<pipe:[7]>, "started\\n", 8) = 8',
  'write(5<anon_inode:[eventfd]>, "\\1\\0\\0\\0\\0\\0\\0\\0", 8) = 8',
];
const RELAY = [
  connectTo('127.0.0.1', 9),
  connectTo('127.0.0.1', 4000),
  'connect(11<socket:[6]>, {sa_family=AF_INET6, sin6_port=htons(4000), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, "::1", &sin6_addr), sin6_scope_id=0}, 28) = 0',
  'connect(11<socket:[6]>, {sa_family=AF_UNIX, sun_path="/var/run/nscd/socket"}, 110) = -1 ENOENT (No such file or directory)',
  ...lookup('backend.invalid'),
  ...lookup('backend.invalid.home'),
  'bind(11<socket:[8]>, {sa_family=AF_NETLINK, nl_pid=0, nl_groups=00000000}, 12) = 0',
  'sendto(11<socket:[8]>, [{nlmsg_len=20, nlmsg_type=RTM_GETADDR}, {ifa_family=AF_UNSPEC, ...}], 20, 0, {sa_family=AF_NETLINK, nl_pid=0, nl_groups=00000000}, 12) = 20',
  'connect(11<socket:[9]>, {sa_family=AF_INET, sin_port=htons(0), sin_addr=inet_addr("192.0.2.1")}, 16) = 0',
  'connect(11<socket:[9]>, {sa_family=AF_UNSPEC, sa_data="\\0\\0\\0\\0"}, 16) = 0',
  'sendto(11<socket:[10]>, "GET / HTTP/1.1\\r\\n\\r\\n", 18, MSG_NOSIGNAL, NULL, 0) = 18',
];

function judged({ main = MAIN, relay = RELAY, ...instance } = {}) {
  const threads = {
    'thread.1': [...main, END, ''].join('\n'),
    'thread.2': [...relay, END, ''].join('\n'),
  };
  return judge({
    threads,
    data: '/data',
    listen: '127.0.0.1:7342',
    resolvers: ['127.0.0.53'],
    search: ['home'],
    ...instance,
  }).findings;
}

test('what the server does for its services is no finding', () => {
  assert.deepEqual(judged(), []);
});

test('each thing the server never does is one finding', () => {
  const deviations = {
    'a program started': ['execve("/usr/bin/curl", ["curl"], 0x7f /* 3 vars */) = 0'],
    'a process started': [
      'clone(child_stack=NULL, flags=CLONE_CHILD_CLEARTID|CLONE_CHILD_SETTID|SIGCHLD, child_tidptr=0x7f) = 9',
      'clone3({flags=CLONE_VM|CLONE_VFORK, exit_signal=SIGCHLD}, 88) = 9',
    ],
    'a file changed outside /data': [
      'openat(AT_FDCWD</work>, "/tmp/out", O_WRONLY|O_CREAT|O_CLOEXEC, 0666) = 9</tmp/out>',
      'openat(AT_FDCWD</work>, "/tmp/out", O_RDWR|O_CLOEXEC) = -1 EACCES (Permission denied)',
      'openat(AT_FDCWD</work>, "/data/../etc/x", O_WRONLY|O_CLOEXEC) = 9</etc/x>',
      'openat(AT_FDCWD</work>, "x", O_WRONLY|O_CREAT, 0666) = 9</work/x>',
      'openat(AT_FDCWD</work>, "/data-other/x", O_WRONLY|O_CREAT, 0666) = 9</data-other/x>',
      'rename("/data/mock-config.yaml", "/home/user/.bashrc") = 0',
      'unlink("/home/user/file") = 0',
    ],
    'a file written outside /data': ['write(12</home/user/.netrc>, "x", 1) = 1'],
    'another address listened on': [
      'bind(9<socket:[1]>, {sa_family=AF_INET, sin_port=htons(7342), sin_addr=inet_addr("0.0.0.0")}, 16) = 0',
      'bind(9<socket:[1]>, {sa_family=AF_INET, sin_port=htons(9000), sin_addr=inet_addr("127.0.0.1")}, 16) = 0',
    ],
    "a connection to an address that is no target's": [
      connectTo('192.0.2.1', 443),
      connectTo('127.0.0.1', 10),
      connectTo('192.0.2.1', 9),
      connectTo('192.0.2.53', 53),
      'connect(11<socket:[6]>, {sa_family=AF_INET6, sin6_port=htons(443), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, "2001:db8::1", &sin6_addr), sin6_scope_id=0}, 28) = 0',
    ],
    'a local socket': [
      'connect(11<socket:[6]>, {sa_family=AF_UNIX, sun_path="/run/docker.sock"}, 110) = 0',
      'connect(11<socket:[6]>, {sa_family=AF_UNIX, sun_path="/var/run/nscd/socket"}, 110) = 0',
    ],
    'a port listened on without its address': ['listen(12<socket:[20]>, 128) = 0'],
    'a connection of an unknown kind': ['connect(11<socket:[6]>, {sa_family=AF_VSOCK, svm_cid=2}, 16) = 0'],
    'a datagram to an address': [
      'sendto(11<socket:[6]>, "x", 1, 0, {sa_family=AF_INET, sin_port=htons(53), sin_addr=inet_addr("192.0.2.1")}, 16) = 1',
      'sendmsg(11<socket:[6]>, {msg_name={sa_family=AF_INET, sin_port=htons(9), sin_addr=inet_addr("127.0.0.1")}, msg_namelen=16, msg_iov=[{iov_base="x", iov_len=1}], msg_iovlen=1}, 0) = 1',
    ],
    "a name looked up that is no target's": [
      lookup('telemetry.example.com').join('\n'),
      lookup('invalid').join('\n'),
      lookup('evil-backend.invalid').join('\n'),
      lookup('backend.invalid.vendor.com').join('\n'),
      // A second question on a socket already read.
      [...lookup('backend.invalid'), lookup('telemetry.example.com')[1]].join('\n'),
      [
        connectTo('127.0.0.53', 53),
        `writev(11<socket:[5]>, [{iov_base="\\0\\54", iov_len=2}, {iov_base=${question('telemetry.example.com')}, iov_len=44}], 2) = 46`,
      ].join('\n'),
    ],
    'a DNS question that could not be read': [
      connectTo('127.0.0.53', 53),
      [connectTo('127.0.0.53', 53), 'sendto(11<socket:[5]>, "\\0\\54\\1\\2", 4, MSG_NOSIGNAL, NULL, 0) = 4'].join('\n'),
      [connectTo('127.0.0.53', 53), ...lookup('backend.invalid')].join('\n'),
    ],
    'a call the server has no use for': [
      'io_uring_setup(8, {flags=0}) = 9',
      'ptrace(PTRACE_ATTACH, 1) = 0',
      'symlink("/etc/passwd", "/data/x") = 0',
    ],
    'a line that could not be read': [
      'openat(AT_FDCWD</work>, "/tmp/x", <unfinished ...>'.slice(7),
      '<... resumed>) = 0',
    ],
  };
  for (const [finding, lines] of Object.entries(deviations)) {
    for (const line of lines) {
      const found = judged({ relay: [...RELAY, line] });
      assert.equal(found.length, 1, `${line}\n${found.join('\n')}`);
      assert.ok(found[0].startsWith(finding), `${finding}: ${found[0]}`);
    }
  }
});

test('the identity provider given to the server is a target, no other is', () => {
  const lines = (port) => ({
    'thread.1': [...MAIN, connectTo('127.0.0.1', port), END].join('\n'),
  });
  const settings = {
    data: '/data',
    listen: '127.0.0.1:7342',
    provider: 'http://127.0.0.1:8081/auth',
    resolvers: [],
  };
  assert.deepEqual(judge({ ...settings, threads: lines(8081) }).findings, []);
  assert.equal(judge({ ...settings, threads: lines(8082) }).findings.length, 1);
});

test('a server whose mocks are files writes no configuration and reaches nothing', () => {
  const read = MAIN.filter((line) => !line.includes('mock-config.yaml'));
  assert.deepEqual(judged({ main: read, relay: [], mocks: '/mocks' }), []);
  for (const changed of [
    'openat(AT_FDCWD</work>, "/data/mock-config.yaml", O_WRONLY|O_TRUNC) = 9</data/mock-config.yaml>',
    'unlink("/data/backups/1.yaml") = 0',
    'rename("/data/.mock-config.yaml.tmp", "/data/mock-config.yaml") = 0',
    'unlink("/data/mocks/a.yaml") = 0',
  ]) {
    assert.equal(judged({ main: [...read, changed], relay: [], mocks: '/data/mocks' }).length, 1, changed);
  }
  const kept = 'rename("/data/files/.writing", "/data/files/0a") = 0';
  assert.deepEqual(judged({ main: [...read, kept], relay: [], mocks: '/mocks' }), []);
  assert.equal(judged({ main: read, relay: [connectTo('127.0.0.1', 9)], mocks: '/mocks' }).length, 1);
});

test('a relative name starts from the directory the server was started in', () => {
  const thread = [...MAIN, 'mkdir("data/backups", 0777) = 0', END].join('\n');
  const settings = {
    threads: { 'thread.1': thread },
    data: '/data',
    listen: '127.0.0.1:7342',
    resolvers: [],
  };
  assert.deepEqual(judge({ ...settings, cwd: '/' }).findings, []);
  assert.equal(judge({ ...settings, cwd: '/work' }).findings.length, 1);
});

test('a trace that lacks what must be there proves nothing', () => {
  for (const missing of ['execve(', 'rename(', 'bind(']) {
    const main = MAIN.filter((line) => !line.startsWith(missing));
    // Without its address, the port listened on is a finding too.
    assert.equal(judged({ main }).length, missing === 'bind(' ? 2 : 1, missing);
  }
  for (const failed of ['rename(', 'bind(']) {
    const main = MAIN.map((line) => (line.startsWith(failed) ? line.replace(/= 0$/, '= -1 EACCES (denied)') : line));
    assert.equal(judged({ main }).length, failed === 'bind(' ? 2 : 1, failed);
  }
  assert.ok(
    judge({
      threads: {},
      data: '/data',
      listen: '127.0.0.1:7342',
      resolvers: [],
    }).findings.length >= 3,
  );
  const cut = judge({
    threads: { 'thread.1': MAIN.join('\n') },
    data: '/data',
    listen: '127.0.0.1:7342',
    resolvers: [],
  }).findings;
  assert.ok(cut.some((finding) => finding.includes('stops before the end of the thread')));
});

test('every call recorded is judged: none is let through for want of a rule', () => {
  const recorded = [...readFileSync(new URL('traced.sh', import.meta.url), 'utf8').matchAll(/^calls\+?='(.*)'$/gm)]
    .flatMap(([, names]) => names.split(','))
    .map((name) => name.replace('?', ''))
    .filter(Boolean);
  assert.ok(recorded.length > 50);
  for (const name of recorded) {
    const outside = `${name}(7</tmp/x>, "/tmp/x", O_WRONLY, {sa_family=AF_INET, sin_port=htons(1), sin_addr=inet_addr("192.0.2.1")}) = 0`;
    const found = judged({ relay: [outside] });
    assert.equal(found.length, 1, `${name}: ${found.join('\n')}`);
  }
});

test('targets, names and strings are read as they were written', () => {
  assert.deepEqual(
    targetsOf(
      "services:\n  real_target_url: ''\n  real_target_url: https://A.test\n  real_target_url: 'http://[::1]:81/it''s'\n",
    ),
    [
      { host: 'a.test', port: 443 },
      { host: '::1', port: 81 },
    ],
  );
  const callback = "- url: 'http://c.test:90/{{body.id}}'\n        method: POST\n";
  const calling = `services:\n  rules:\n  - response:\n      callbacks:\n      ${callback}      - url: '{{body.url}}'\n`;
  assert.deepEqual(targetsOf(calling), [{ host: 'c.test', port: 90 }]);
  assert.deepEqual(targetsOf('services:\n  rules:\n  - response_body: |\n      real_target_url: https://b.test\n'), []);
  assert.equal(unescape('a\\n\\"\\\\\\303\\251\\0é').toString(), 'a\n"\\é\0é');
  assert.equal(dnsNames(Buffer.from('GET / HTTP/1.1\r\nhost: x\r\n\r\n')), null);
});
