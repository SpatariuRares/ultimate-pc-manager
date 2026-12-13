#!/bin/sh
# Idle CPU and memory of a running app (#378, #379), on macOS and Linux.
# Waits a warm-up, samples CPU % of one core and resident memory at a fixed
# interval, then prints average/min/max and the physical footprint. The steps
# and the results table are in docs/reviews/idle-usage.md.
#
#   sh scripts/measure-idle.sh <pid>                 # 15 s warm-up, 30 samples every 2 s
#   sh scripts/measure-idle.sh                       # find ultimate-pc-manager by name
#   sh scripts/measure-idle.sh --name foo            # find another process by name
#   sh scripts/measure-idle.sh --warmup 1 --interval 1 --count 5 <pid>   # quick check
#   printf '1.0 102400\n3.0 204800\n' | sh scripts/measure-idle.sh --stats
#
# --stats reads "<cpu %> <rss KB>" lines on stdin and prints only the summary,
# so the arithmetic can be checked on fixed samples.
# Environment defaults: MEASURE_WARMUP, MEASURE_INTERVAL, MEASURE_COUNT.
#
# CPU: on macOS `ps -o %cpu=` (the decaying average the 2026-12-13 baseline
# used); on Linux the utime+stime delta of /proc/<pid>/stat over each interval,
# because Linux `ps` reports the average since the process started.
set -eu

warmup=${MEASURE_WARMUP:-15}
interval=${MEASURE_INTERVAL:-2}
count=${MEASURE_COUNT:-30}
name=ultimate-pc-manager
pid=

usage() { sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; }
die() { echo "measure-idle: $*" >&2; exit 2; }

# Summary of "<cpu %> <rss KB>" lines on stdin.
stats() {
  awk '
    NF >= 2 {
      n++; c = $1 + 0; r = $2 / 1024
      cs += c; rs += r
      if (n == 1 || c < cmin) cmin = c; if (n == 1 || c > cmax) cmax = c
      if (n == 1 || r < rmin) rmin = r; if (n == 1 || r > rmax) rmax = r
    }
    END {
      if (n == 0) { print "measure-idle: no samples" > "/dev/stderr"; exit 1 }
      printf "Samples: %d\n", n
      printf "CPU (%% of one core): avg %.1f, min %.1f, max %.1f\n", cs / n, cmin, cmax
      printf "RSS (MB): avg %.1f, min %.1f, peak %.1f\n", rs / n, rmin, rmax
    }'
}

while [ $# -gt 0 ]; do
  case $1 in
    --stats) stats; exit ;;
    --warmup) [ $# -ge 2 ] || die "--warmup needs seconds"; warmup=$2; shift 2 ;;
    --interval) [ $# -ge 2 ] || die "--interval needs seconds"; interval=$2; shift 2 ;;
    --count) [ $# -ge 2 ] || die "--count needs a number"; count=$2; shift 2 ;;
    --name) [ $# -ge 2 ] || die "--name needs a process name"; name=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) die "unknown option $1 (see --help)" ;;
    *) pid=$1; shift ;;
  esac
done

if [ -z "$pid" ]; then
  pid=$(pgrep -x "$name" | head -n 1 || true)
  [ -n "$pid" ] || die "no running process named $name (pass a PID)"
fi
alive() { kill -0 "$pid" 2>/dev/null; }
alive || die "no process with PID $pid"

os=$(uname -s)
case $os in Darwin|Linux) ;; *) die "unsupported system $os (use measure-idle.ps1 on Windows)" ;; esac

# CPU ticks (utime + stime) of the process on Linux; the command name may hold spaces.
ticks() { sed 's/^.*) //' "/proc/$pid/stat" | awk '{ print $12 + $13 }'; }
if [ "$os" = Linux ]; then
  rss_kb() { awk '/^VmRSS:/ { print $2 }' "/proc/$pid/status"; }
  comm=$(cat "/proc/$pid/comm")
else
  rss_kb() { ps -o rss= -p "$pid" | tr -d ' '; }
  comm=$(ps -o comm= -p "$pid")
fi

echo "Process $pid ($comm) on $os: warm-up ${warmup}s, $count samples every ${interval}s"
sleep "$warmup"

samples=$(
  if [ "$os" = Linux ]; then
    hz=$(getconf CLK_TCK)
    prev=$(ticks)
  fi
  i=0
  while [ "$i" -lt "$count" ]; do
    sleep "$interval"
    alive || die "process $pid exited during sampling"
    if [ "$os" = Linux ]; then
      now=$(ticks)
      cpu=$(awk -v d="$((now - prev))" -v hz="$hz" -v s="$interval" 'BEGIN { printf "%.1f", d * 100 / (hz * s) }')
      prev=$now
    else
      cpu=$(ps -o %cpu= -p "$pid" | tr -d ' ')
    fi
    echo "$cpu $(rss_kb)"
    i=$((i + 1))
  done
)
printf '%s\n' "$samples" | stats

if [ "$os" = Darwin ]; then
  # "name [pid]: 64-bit    Footprint: 246 MB (16384 bytes per page)"
  fp=$(footprint "$pid" 2>/dev/null | sed -n 's/.*Footprint: \([0-9.]* [KMGT]*B\).*/\1/p' | head -n 1)
  echo "Footprint: ${fp:-unavailable (footprint needs the same user or sudo)}"
else
  awk '/^Pss:/ { pss = $2 } /^Private_(Clean|Dirty):/ { priv += $2 }
       END { if (pss == "") print "Footprint: unavailable (/proc/'"$pid"'/smaps_rollup not readable)"
             else printf "Footprint: Pss %.1f MB, Private %.1f MB\n", pss / 1024, priv / 1024 }' \
    "/proc/$pid/smaps_rollup" 2>/dev/null || echo "Footprint: unavailable (/proc/$pid/smaps_rollup not readable)"
fi
