#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq openssh-server
sudo useradd --create-home --shell /bin/bash winktermtest
echo 'winktermtest:winkterm-ci-password' | sudo chpasswd
sudo -u winktermtest sh -c 'printf "hello from CI\n" > /home/winktermtest/ci-test-file.txt'
sudo -u winktermtest ln -s /etc /home/winktermtest/escape-external
sudo -u winktermtest mkdir /home/winktermtest/real-folder
sudo -u winktermtest ln -s real-folder /home/winktermtest/internal-dir-link
sudo -u winktermtest ln -s ci-test-file.txt /home/winktermtest/internal-file-link
ssh-keygen -q -t rsa -b 3072 -m PEM -N "" -f "$RUNNER_TEMP/winkterm_ci_client"
sudo install -d -m 0700 -o winktermtest -g winktermtest /home/winktermtest/.ssh
sudo install -m 0600 -o winktermtest -g winktermtest "$RUNNER_TEMP/winkterm_ci_client.pub" /home/winktermtest/.ssh/authorized_keys
echo "WINKTERM_SSH_E2E_CLIENT_KEY=$RUNNER_TEMP/winkterm_ci_client" >> "$GITHUB_ENV"
sudo install -d -m 0755 /run/sshd
fixture="$RUNNER_TEMP/winkterm-ssh-e2e"
mkdir -p "$fixture"
ssh-keygen -q -t ed25519 -N "" -f "$fixture/host_ed25519"
cat > "$fixture/sshd_config" <<EOF
Port 23222
ListenAddress 127.0.0.1
AddressFamily inet
HostKey $fixture/host_ed25519
PidFile $fixture/sshd.pid
PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no
PermitRootLogin no
PubkeyAuthentication yes
AllowUsers winktermtest
Subsystem sftp internal-sftp
PrintMotd no
LogLevel ERROR
EOF
sudo /usr/sbin/sshd -t -f "$fixture/sshd_config"
sudo /usr/sbin/sshd -f "$fixture/sshd_config" -E "$fixture/sshd.log"
fingerprint="$(ssh-keygen -lf "$fixture/host_ed25519.pub" -E sha256 | awk '{print $2}')"
echo "WINKTERM_SSH_E2E_FINGERPRINT=$fingerprint" >> "$GITHUB_ENV"
echo "Isolated OpenSSH fixture ready on loopback 127.0.0.1:23222"
