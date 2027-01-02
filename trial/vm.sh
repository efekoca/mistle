#!/bin/bash
# vm.sh 12|13 deb|image: on a runner, Debian in a virtual machine with a screen of its own, and real.sh in it.
set -euo pipefail
sudo apt-get update -q > /dev/null; sudo apt-get install -y -q --no-install-recommends qemu-system-x86 qemu-utils cloud-image-utils > /dev/null 2>&1
name=$([ "$1" = 12 ] && echo bookworm || echo trixie); cd /tmp
curl -sSfLo disk "https://cloud.debian.org/images/cloud/$name/latest/debian-$1-generic-amd64.qcow2"; qemu-img resize -q disk 24G
ssh-keygen -q -t ed25519 -N '' -f key; printf '#cloud-config\ndisable_root: false\nusers:\n  - name: root\n    ssh_authorized_keys: ["%s"]\n' "$(cat key.pub)" > user; cloud-localds seed user
sudo qemu-system-x86_64 -enable-kvm -cpu host -smp 4 -m 10G -drive file=disk,if=virtio -drive file=seed,if=virtio,format=raw -nic user,hostfwd=tcp::2222-:22 \
  -vga none -device virtio-vga,xres=1280,yres=800 -display none -device virtio-rng-pci -daemonize
in_vm() { ssh -q -p 2222 -i key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ServerAliveInterval=15 -o ConnectTimeout=5 root@127.0.0.1 "$@"; }
for _ in $(seq 60); do in_vm true && break; sleep 2; done
tar -C / -c w/trial w/stage | in_vm "tar -C / -x; mkdir -m 777 -p /w/out; chmod -R a+rX /w; cloud-init status --wait > /dev/null; ls /dev/dri"
in_vm "bash /w/trial/real.sh $2" || true
in_vm "tar -C /w/out -c ." | sudo tar -C /w/out -x --no-overwrite-dir
