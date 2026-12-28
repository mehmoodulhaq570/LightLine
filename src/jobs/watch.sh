# Ends what LightLine started, once LightLine is gone: src/jobs/unix.rs.
# LightLine says "+ <session>" and "- <session>" on standard input, which
# the system closes when it ends, also by a crash or a forced kill.
trap '' HUP INT TERM QUIT
sessions=' '
while read -r sign session; do
  case $sign in
    +) sessions="$sessions$session " ;;
    -) case $sessions in
         *" $session "*) sessions="${sessions%%" $session "*} ${sessions#*" $session "}" ;;
       esac ;;
  esac
done
# To every process group, and on Linux to what made groups of its own, as
# a shell does for its jobs. macOS has no /proc.
end() {
  for session in $sessions; do kill "-$1" "-$session"; done
  for stat in /proc/[0-9]*/stat; do
    read -r line < "$stat" || continue
    set -- "$1" ${line##*) }
    case $sessions in *" $5 "*) process=${stat#/proc/}; kill "-$1" "${process%/stat}" ;; esac
  done
}
[ "$sessions" = ' ' ] && exit
end TERM
sleep 1
end KILL
