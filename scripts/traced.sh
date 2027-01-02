#!/usr/bin/env bash
# Runs Mimicway under strace, for scripts/syscall-trace.mjs to judge once it has exited:
#   scripts/traced.sh <empty directory> <command> [argument...]
#
# What the judge holds the server to (its data directory, its address, its identity provider, its mocks as files) is noted in
# `instance`, from the environment given here, not from what the server says.
#
# The command takes the place of this script (same process id, so that whoever started it can stop it) and strace
# watches from aside (-D). One file per thread (-ff), whole buffers (-s: the configuration written and the names looked
# up are read from them), the path behind each descriptor (-y). Only the calls below stop the process, the others run at
# full speed (--seccomp-bpf). They are all the ways in Linux to start a program, to change a file by its name, to open
# one for writing, to reach a socket, and to do either behind the trace's back (io_uring, another process's memory); a
# name this machine's strace does not know is skipped (?).
set -euo pipefail

calls='execve,?execveat,clone,?clone3,?fork,?vfork'
calls+=',?open,openat,?openat2,?creat,?rename,?renameat,renameat2,?link,linkat,?symlink,symlinkat,?unlink,unlinkat'
calls+=',?mkdir,mkdirat,?rmdir,?mknod,mknodat,truncate,?chmod,fchmodat,?fchmodat2,?chown,fchownat,?lchown,utimensat'
calls+=',?utimes,?utime,?futimesat,setxattr,lsetxattr,removexattr,lremovexattr,?setxattrat,?removexattrat'
calls+=',mount,umount2,?move_mount,pivot_root,chroot,?open_tree,?fsopen,?open_by_handle_at'
calls+=',bind,listen,connect,sendto,sendmsg,sendmmsg,write,writev'
calls+=',?io_uring_setup,ptrace,process_vm_writev,?pidfd_getfd,?memfd_create,?bpf,?init_module,?finit_module,?kexec_load'

out=$1
shift
if [ -n "$(ls -A "$out")" ]; then
  echo "traced.sh: $out is not empty: an older trace would be judged with this one" >&2
  exit 2
fi
auth=${AUTH_ENABLED:-false}
{
  echo "cwd=$PWD"
  echo "data=$(realpath -m "${DATA_PATH:-./data}")"
  echo "listen=${BIND_ADDRESS:-127.0.0.1}:${PORT:-7342}"
  if [ -n "${MOCKS_DIR:-}" ]; then echo "mocks=$(realpath -m "$MOCKS_DIR")"; fi
  if [ "${auth,,}" = true ]; then echo "provider=${OIDC_ISSUER:-${KEYCLOAK_URL:-}}"; fi
} > "$out/instance"
exec strace -D --seccomp-bpf -ff -y -s 4194304 -e signal=none -e "trace=$calls" -o "$out/thread" -- "$@"
