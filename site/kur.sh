#!/usr/bin/env bash
# Riva Desk aktarıcı sunucusunu kurar ya da günceller.
#   curl -fsSL https://rivadesk.vercel.app/kur.sh | sudo bash
# Kaldırmak için:
#   curl -fsSL https://rivadesk.vercel.app/kur.sh | sudo bash -s kaldir
set -euo pipefail

SITE=${RIVADESK_SITE:-https://rivadesk.vercel.app}
PORT=7419
PROGRAM=/usr/local/bin/rivadesk-aktarici
SERVIS=/etc/systemd/system/rivadesk-aktarici.service

dur() { echo "Hata: $*" >&2; exit 1; }

kaldir() {
    systemctl disable --now rivadesk-aktarici 2>/dev/null || true
    rm -f "$PROGRAM" "$SERVIS"
    systemctl daemon-reload
    echo "Aktarıcı kaldırıldı. Kimlik kayıtları /var/lib/rivadesk içinde duruyor."
}

kur() {
    local ozet gecici ip
    case $(uname -m) in
        x86_64) ozet=@OZET-X86@ ;;
        aarch64) ozet=@OZET-ARM@ ;;
        *) dur "bu işlemci desteklenmiyor: $(uname -m)" ;;
    esac
    gecici=$(mktemp)
    trap "rm -f '$gecici'" EXIT
    echo "İndiriliyor..."
    curl -fsSL --retry 3 -o "$gecici" "$SITE/indir/rivadesk-aktarici-$(uname -m)" || dur "program indirilemedi"
    echo "$ozet  $gecici" | sha256sum -c --status || dur "indirilen dosya bozuk, yeniden deneyin"
    install -m755 "$gecici" "$PROGRAM"

    cat > "$SERVIS" <<X
[Unit]
Description=Riva Desk aktarici
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$PROGRAM /var/lib/rivadesk/kimlikler.txt [::]:$PORT
DynamicUser=yes
StateDirectory=rivadesk
Restart=always
RestartSec=2
LimitNOFILE=65536
ProtectHome=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX

[Install]
WantedBy=multi-user.target
X
    systemctl daemon-reload
    systemctl enable --quiet rivadesk-aktarici
    systemctl restart rivadesk-aktarici
    sleep 2
    systemctl is-active --quiet rivadesk-aktarici || {
        journalctl -u rivadesk-aktarici -n 10 --no-pager >&2 || true
        dur "aktarıcı başlamadı"
    }

    if command -v ufw >/dev/null && ufw status | grep -q "^Status: active"; then
        ufw allow $PORT/tcp >/dev/null && echo "Güvenlik duvarında (ufw) $PORT açıldı."
    elif command -v firewall-cmd >/dev/null && firewall-cmd --state >/dev/null 2>&1; then
        firewall-cmd --quiet --permanent --add-port=$PORT/tcp && firewall-cmd --quiet --reload
        echo "Güvenlik duvarında (firewalld) $PORT açıldı."
    fi

    ip=$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p' || true)
    echo
    echo "Aktarıcı çalışıyor."
    echo "Sunucunun ağ adresi: ${ip:-bulunamadı}"
    echo "Adres 10., 172. veya 192.168. ile başlıyorsa sağlayıcınızın panelindeki genel IP'yi kullanın."
    echo "Sağlayıcınızın ayrı bir güvenlik duvarı varsa orada TCP $PORT'u açın."
}

[ "$(id -u)" = 0 ] || dur "yönetici yetkisi gerekiyor, komutu sudo ile çalıştırın"
[ -d /run/systemd/system ] || dur "bu kurulum systemd kullanan bir Linux ister"
command -v curl >/dev/null || dur "curl kurulu değil"
if [ "${1:-kur}" = kaldir ]; then kaldir; else kur; fi
