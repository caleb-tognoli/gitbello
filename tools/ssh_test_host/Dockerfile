# A throwaway SSH host for gitbello's opt-in real-ssh test (tools/ssh_test_host.sh).
# Key login only, as user `git`; agent forwarding allowed. iproute2's tc
# adds latency (`ssh_test_host.sh latency`).
FROM alpine:3.21
RUN apk add --no-cache openssh git iproute2 \
 && adduser -D -s /bin/sh git \
 && sed -i 's/^git:!/git:*/' /etc/shadow \
 && mkdir -p /home/git/.ssh \
 && chmod 700 /home/git/.ssh \
 && chown -R git:git /home/git/.ssh \
 && ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/ssh_host_ed25519_key
COPY sshd_config /etc/ssh/sshd_config
# The client's public key comes in AUTHORIZED_KEY at `docker run`.
CMD ["sh", "-c", "printf '%s\\n' \"$AUTHORIZED_KEY\" > /home/git/.ssh/authorized_keys && chown git:git /home/git/.ssh/authorized_keys && chmod 600 /home/git/.ssh/authorized_keys && exec /usr/sbin/sshd -D -e"]
