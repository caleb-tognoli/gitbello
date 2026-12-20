#!/bin/sh
# A throwaway SSH host in Docker for gitbello's opt-in real-ssh test
# (rust/crates/gitbello-core/tests/ssh_docker.rs).
#
#   sh tools/ssh_test_host.sh up      build the image, start the container, write the scratch dir
#   sh tools/ssh_test_host.sh rekey   give the host a new host key (the test's changed-key case)
#   sh tools/ssh_test_host.sh latency <ms>|off   delay the host's replies (round trip + ms)
#   sh tools/ssh_test_host.sh put <dir> <name>   copy a local repository to /home/git/<name>
#   sh tools/ssh_test_host.sh down    stop the container (the next `up` replaces it)
#
# `up` prints the scratch dir and writes `<scratch>/env.sh`; source it, then
#   cargo test -p gitbello-core --test core ssh_docker::
# The scratch dir holds a fresh client key, an ssh_config (host `gbdocker`,
# and `gbdocker-hashed` with HashKnownHosts) and empty known_hosts files:
# the test never touches your own ~/.ssh.
#
# GB_SSH_CONTAINER (default gb-ssh-b1-sshd), GB_SSH_PORT (default 2221) and
# GB_SSH_SCRATCH (default <temp>/<container>) override the defaults.
set -eu

NAME=${GB_SSH_CONTAINER:-gb-ssh-b1-sshd}
PORT=${GB_SSH_PORT:-2221}
HERE=$(cd "$(dirname "$0")" && pwd)
SCRATCH=${GB_SSH_SCRATCH:-${TMPDIR:-/tmp}/$NAME}

# A path as the native tools want it (C:/… under Git Bash on Windows).
native() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi
}

case "${1:-}" in
up)
  rm -rf "$SCRATCH"
  mkdir -p "$SCRATCH"
  ssh-keygen -q -t ed25519 -N "" -C gitbello-test -f "$SCRATCH/id_ed25519"
  if command -v icacls >/dev/null 2>&1; then
    # Windows' OpenSSH refuses a private key others can read.
    MSYS_NO_PATHCONV=1 icacls "$(cygpath -w "$SCRATCH/id_ed25519")" /inheritance:r /grant:r "${USERDOMAIN:+$USERDOMAIN\\}$USERNAME:F" >/dev/null
  fi
  docker build -q -t "$NAME" "$HERE/ssh_test_host" >/dev/null
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  docker run -d --name "$NAME" --cap-add NET_ADMIN -p "127.0.0.1:$PORT:22" \
    -e AUTHORIZED_KEY="$(cat "$SCRATCH/id_ed25519.pub")" "$NAME" >/dev/null
  : > "$SCRATCH/known_hosts"
  : > "$SCRATCH/known_hosts_hashed"
  DIR=$(native "$SCRATCH")
  cat > "$SCRATCH/ssh_config" <<EOF
Host gbdocker gbdocker-hashed
  HostName 127.0.0.1
  Port $PORT
  User git
  IdentityFile $DIR/id_ed25519
  IdentitiesOnly yes
  GlobalKnownHostsFile $DIR/no_global_known_hosts
  StrictHostKeyChecking yes
Host gbdocker
  UserKnownHostsFile $DIR/known_hosts
Host gbdocker-hashed
  UserKnownHostsFile $DIR/known_hosts_hashed
  HashKnownHosts yes
EOF
  cat > "$SCRATCH/env.sh" <<EOF
export GITBELLO_SSH_DOCKER='$DIR'
export GB_SSH_CONTAINER='$NAME'
export GB_SSH_PORT='$PORT'
EOF
  # Wait for sshd to answer.
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if docker exec "$NAME" sh -c 'nc -z 127.0.0.1 22' >/dev/null 2>&1; then break; fi
    sleep 0.5
  done
  echo "$SCRATCH"
  ;;
rekey)
  docker exec "$NAME" sh -c 'rm -f /etc/ssh/ssh_host_ed25519_key* && ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/ssh_host_ed25519_key && kill -HUP 1'
  sleep 1
  ;;
latency)
  case "${2:-}" in
  off) docker exec "$NAME" tc qdisc del dev eth0 root 2>/dev/null || true ;;
  *[!0-9]*|'') echo "usage: sh tools/ssh_test_host.sh latency <ms>|off" >&2; exit 2 ;;
  *) docker exec "$NAME" tc qdisc replace dev eth0 root netem delay "${2}ms" ;;
  esac
  ;;
put)
  [ -d "${2:-}" ] && [ -n "${3:-}" ] || { echo "usage: sh tools/ssh_test_host.sh put <dir> <name>" >&2; exit 2; }
  # Git Bash would turn /home/… into a Windows path.
  MSYS_NO_PATHCONV=1 docker exec "$NAME" rm -rf "/home/git/$3"
  MSYS_NO_PATHCONV=1 docker cp "$(native "$2")" "$NAME:/home/git/$3"
  MSYS_NO_PATHCONV=1 docker exec "$NAME" chown -R git:git "/home/git/$3"
  echo "ssh://gbdocker/home/git/$3"
  ;;
down)
  docker stop "$NAME" >/dev/null 2>&1 || true
  ;;
*)
  echo "usage: sh tools/ssh_test_host.sh up|rekey|latency|put|down" >&2
  exit 2
  ;;
esac
