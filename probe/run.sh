exe=$PWD/src-tauri/target/release/conformica; [ "$RUNNER_OS" = Windows ] && exe=$exe.exe
shot(){ f=$PWD/shot.png; rm -f "$f"
 case $RUNNER_OS in Linux) import -window root "$f";; macOS) screencapture -x "$f"; sips -Z 1600 "$f" >/dev/null;; *) powershell -NoProfile -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \$m=New-Object System.Drawing.Bitmap \$b.Width,\$b.Height; [System.Drawing.Graphics]::FromImage(\$m).CopyFromScreen(0,0,0,0,\$m.Size); \$m.Save('$(cygpath -w "$f")')";; esac
 echo "SHOT $1"; base64 < "$f" | tr -d '\n' | fold -w 2000; echo; echo ENDSHOT; }
go(){ z=$1; n=$(basename $z .zip); log=$PWD/$n.log; : > "$log"; L=$log; Z=$z
  [ "$RUNNER_OS" = Windows ] && { L=$(cygpath -w "$log"); Z=$(cygpath -w "$z"); }
  CONFORMICA_PROBE_LOG="$L" "$exe" "$Z" >/dev/null 2>&1 & pid=$!
  for i in $(seq $2); do sleep 1; grep -q '^END' "$log" && break; done; sleep .3; }
stop(){ if [ "$RUNNER_OS" = Windows ]; then taskkill //F //IM conformica.exe >/dev/null; else kill $pid; fi; sleep .7; }
go $PWD/zips/case-12-never-wait.zip 45; stop
powershell -NoProfile -Command "(New-Object -ComObject Shell.Application).MinimizeAll()"; sleep 1
for z in $PWD/zips/case-12-never-Terminate.zip; do go $z 22; echo "=== $1 $n"; cat "$log"
 [ $n = case-12-never-Terminate ] && shot term-$RUNNER_OS-$1; stop; done
if [ $1 = new ]; then # the same window with the system in dark mode
 case $RUNNER_OS in Linux) export GTK_THEME=Adwaita:dark;; macOS) defaults write -g AppleInterfaceStyle Dark;; *) reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' //v AppsUseLightTheme //t REG_DWORD //d 0 //f;; esac
 go $PWD/zips/case-12-never-Terminate.zip 22; shot dark-$RUNNER_OS; stop; fi
exit 0
