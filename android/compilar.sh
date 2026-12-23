#!/bin/bash
# Compila o APK sem Gradle. ANDROID_JAR aponta para o android.jar da API 35.
set -e
cd "$(dirname "$0")"
JAR=${ANDROID_JAR:-/tmp/ref/android-platforms/android-35/android.jar}
RES=${ANDROID_RES:-/tmp/ref/android-platforms/android-32/android.jar}  # o aapt antigo nao le os recursos da API 34+
CHAVE=${CHAVE:-../chave/telaextra.jks}
rm -rf obra; mkdir -p obra/gen obra/cls
aapt package -f -m -J obra/gen -M AndroidManifest.xml -S res -I "$RES"
javac -nowarn -source 8 -target 8 -bootclasspath "$JAR" -d obra/cls $(find src obra/gen -name '*.java') 2>&1 | grep -v -i 'warning\|JAVA_TOOL\|^Note' || true
dalvik-exchange --dex --min-sdk-version=24 --output=obra/classes.dex obra/cls
aapt package -f -M AndroidManifest.xml -S res -A assets -I "$RES" -F obra/base.apk
(cd obra && aapt add base.apk classes.dex >/dev/null)
zipalign -f 4 obra/base.apk obra/alinhado.apk
apksigner sign --ks "$CHAVE" --ks-pass pass:telaextra --out TelaExtra.apk obra/alinhado.apk
apksigner verify --print-certs TelaExtra.apk | head -2
ls -la TelaExtra.apk
