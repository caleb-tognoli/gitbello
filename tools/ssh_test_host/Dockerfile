# A throwaway SSH host for gitbello's opt-in real-ssh test (tools/ssh_test_host.sh).
# Key login only, as user `git`; agent forwarding allowed. iproute2's tc
# adds latency (`ssh_test_host.sh latency`). `sh` is busybox's; the login shell
# is bash with a .bashrc as Debian ships it, which sets PATH (as nvm does)
# below the line that leaves other than interactive shells.
FROM alpine:3.21
RUN apk add --no-cache openssh git iproute2 bash \
 && adduser -D -s /bin/bash git \
 && sed -i 's/^git:!/git:*/' /etc/shadow \
 && mkdir -p /home/git/.ssh \
 && chmod 700 /home/git/.ssh \
 && chown -R git:git /home/git/.ssh \
 && printf '%s\n' 'case $- in *i*) ;; *) return ;; esac' 'echo "welcome to $HOSTNAME"' \
    '[ ! -e ~/slow-login ] || sleep 60' 'export PATH="$HOME/tools:$PATH"' > /home/git/.bashrc \
 && echo '. ~/.bashrc' > /home/git/.bash_profile \
 && ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/ssh_host_ed25519_key
COPY sshd_config /etc/ssh/sshd_config
# The client's public key comes in AUTHORIZED_KEY at `docker run`.
CMD ["sh", "-c", "printf '%s\\n' \"$AUTHORIZED_KEY\" > /home/git/.ssh/authorized_keys && chown git:git /home/git/.ssh/authorized_keys && chmod 600 /home/git/.ssh/authorized_keys && exec /usr/sbin/sshd -D -e"]
