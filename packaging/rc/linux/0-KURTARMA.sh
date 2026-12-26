#!/usr/bin/env bash
# Perdeon - display rescue. Needs only the rescue/ folder; works without a terminal window too.
cd "$(dirname "$0")" || exit 1
export PERDEON_RESCUE_LANG=tr

printf '\n  Perdeon - Ekran kurtarma\n\n'
if [ -f rescue/perdeon-rescue.sh ]; then
    bash rescue/perdeon-rescue.sh emergency
    result=$?
else
    echo '  Kurtarma dosyası bulunamadı. Arşivi bir klasöre tam olarak açıp oradan yeniden deneyin.'
    echo '  Oturumu kapatıp yeniden açmak da ekran düzenini geri getirir.'
    result=1
fi

if [ -t 0 ] && [ -z "${PERDEON_KIT_NO_PAUSE:-}" ]; then
    printf '\n  Pencereyi kapatmak için Enter tuşuna basın. '
    read -r _
fi
exit $result
