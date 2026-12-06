#!/usr/bin/env bash
set -euo pipefail

# Script đo độ bền nhiệt độ, throttle, CPU và RAM cho Raspberry Pi 5 "Lyra trong cốc" (Thẻ M36).
# Chạy trực tiếp trên Raspberry Pi 5 (hoặc thử nghiệm trong container arm64 với vcgencmd giả trong PATH).
# Lưu ý: script chỉ thu thập số liệu & in tóm tắt; chưa chạy trên phần cứng Pi 5 thật.

MINUTES=30
INTERVAL=10
SAMPLES_OVERRIDE=""
OUT_CSV=""
FAIL_ON_THROTTLE=0

usage() {
  cat <<'EOF'
Sử dụng: ./deploy/cup/soak.sh [tuỳ chọn]

Thu thập định kỳ nhiệt độ SoC, nhiệt PMIC (`measure_temp pmic`), xung GPU V3D
(`measure_clock v3d`), cờ throttle/under-voltage (`get_throttled`, đạt khi `0x0`),
%CPU & RSS của chromium và liva-cup-bridge, và RAM trống ra tệp CSV rồi in tóm tắt.
Lưu ý: lần nghiệm thu 30 phút cần chạy khi Pi 5 đặt TRONG VỎ CỐC ĐÓNG NẮP.

Tuỳ chọn:
  --minutes N         Thời lượng đo theo phút (số nguyên dương, mặc định: 30)
  --interval S        Chu kỳ lấy mẫu theo giây (số nguyên dương, mặc định: 10)
  --samples N         Ghi đè trực tiếp số mẫu cần lấy (tuỳ chọn, hữu ích khi thử nhanh)
  --output <path>     Đường dẫn tệp CSV đầu ra (mặc định: /var/tmp/liva-cup-soak-<YYYYMMDD-HHMMSS>.csv)
  --fail-on-throttle  Thoát mã 3 nếu có bất kỳ bit under-voltage hoặc throttle nào bật trong lượt đo
  -h, --help          Hiển thị hướng dẫn này
EOF
}

is_positive_int() {
  [[ "$1" =~ ^[1-9][0-9]*$ ]]
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --minutes)
      if [[ $# -lt 2 || ! $(is_positive_int "${2:-}" && echo ok) ]]; then
        echo "[error] --minutes phải là số nguyên dương (nhận: '${2:-}')." >&2
        exit 2
      fi
      MINUTES="$2"
      shift 2
      ;;
    --interval)
      if [[ $# -lt 2 || ! $(is_positive_int "${2:-}" && echo ok) ]]; then
        echo "[error] --interval phải là số nguyên dương (nhận: '${2:-}')." >&2
        exit 2
      fi
      INTERVAL="$2"
      shift 2
      ;;
    --samples)
      if [[ $# -lt 2 || ! $(is_positive_int "${2:-}" && echo ok) ]]; then
        echo "[error] --samples phải là số nguyên dương (nhận: '${2:-}')." >&2
        exit 2
      fi
      SAMPLES_OVERRIDE="$2"
      shift 2
      ;;
    --output)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "[error] --output cần đường dẫn tệp CSV." >&2
        exit 2
      fi
      OUT_CSV="$2"
      shift 2
      ;;
    --fail-on-throttle)
      FAIL_ON_THROTTLE=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "[error] Tham số không hỗ trợ: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if ! command -v vcgencmd >/dev/null 2>&1; then
  echo "[error] Không tìm thấy 'vcgencmd' trong PATH (cần chạy trên Raspberry Pi OS hoặc gắn mock vcgencmd vào PATH)." >&2
  exit 1
fi
if ! command -v awk >/dev/null 2>&1; then
  echo "[error] Không tìm thấy 'awk' trong PATH." >&2
  exit 1
fi
if ! command -v ps >/dev/null 2>&1; then
  echo "[error] Không tìm thấy 'ps' trong PATH." >&2
  exit 1
fi

if [[ -n "$SAMPLES_OVERRIDE" ]]; then
  TOTAL_SAMPLES="$SAMPLES_OVERRIDE"
else
  TOTAL_SAMPLES=$(( (MINUTES * 60 + INTERVAL - 1) / INTERVAL ))
  if [[ "$TOTAL_SAMPLES" -lt 1 ]]; then
    TOTAL_SAMPLES=1
  fi
fi

if [[ -z "$OUT_CSV" ]]; then
  STAMP="$(date +%Y%m%d-%H%M%S)"
  OUT_CSV="/var/tmp/liva-cup-soak-${STAMP}.csv"
fi

mkdir -p "$(dirname "$OUT_CSV")"

CSV_HEADER="timestamp_utc,sample_idx,temp_c,throttled_hex,under_voltage_now,arm_freq_capped_now,throttled_now,soft_temp_limit_now,under_voltage_occurred,arm_freq_capped_occurred,throttled_occurred,soft_temp_limit_occurred,chromium_cpu_pct,chromium_rss_kib,bridge_cpu_pct,bridge_rss_kib,mem_available_mib,mem_free_mib,v3d_clock_mhz,pmic_temp_c"
printf '%s\n' "$CSV_HEADER" >"$OUT_CSV"

read_temp_c() {
  local raw
  raw="$(vcgencmd measure_temp 2>/dev/null || true)"
  # Chuẩn Pi OS: temp=54.2'C
  printf '%s\n' "$raw" | sed -nE "s/.*temp=([0-9]+(\.[0-9]+)?).*/\1/p" | head -n 1
}

read_pmic_temp_c() {
  local raw val
  raw="$(vcgencmd measure_temp pmic 2>/dev/null || true)"
  # Chuẩn Pi 5: temp=58.2'C (trả NA nếu không có cảm biến PMIC hoặc mock cũ)
  val="$(printf '%s\n' "$raw" | sed -nE "s/.*temp=([0-9]+(\.[0-9]+)?).*/\1/p" | head -n 1)"
  printf '%s\n' "${val:-NA}"
}

read_v3d_clock_mhz() {
  local raw hz
  raw="$(vcgencmd measure_clock v3d 2>/dev/null || true)"
  # Chuẩn Pi OS: frequency(46)=910000000 hoặc frequency(0)=910000000 (Hz -> MHz)
  hz="$(printf '%s\n' "$raw" | sed -nE 's/.*frequency\([^)]*\)=([0-9]+).*/\1/p' | head -n 1)"
  if [[ -n "$hz" ]]; then
    awk -v h="$hz" 'BEGIN { printf "%.1f\n", h / 1000000.0 }'
  else
    printf 'NA\n'
  fi
}

read_throttled_hex() {
  local raw
  raw="$(vcgencmd get_throttled 2>/dev/null || true)"
  # Chuẩn Pi OS: throttled=0x50005
  printf '%s\n' "$raw" | sed -nE 's/.*throttled=(0[xX][0-9a-fA-F]+).*/\1/p' | head -n 1
}

read_mem_mib() {
  if [[ -r /proc/meminfo ]]; then
    awk '
      /^MemAvailable:/ { avail = int($2 / 1024) }
      /^MemFree:/      { free  = int($2 / 1024) }
      END {
        if (avail == "") avail = 0
        if (free  == "") free  = 0
        printf "%d %d\n", avail, free
      }
    ' /proc/meminfo
  elif command -v free >/dev/null 2>&1; then
    free -m | awk '/^Mem:/ { printf "%d %d\n", ($7 != "" ? $7 : $4), $4 }'
  else
    printf '0 0\n'
  fi
}

read_proc_stats() {
  # Tổng hợp %CPU và RSS (KiB) theo hai nhóm: chromium* và liva-cup-bridge.
  # Loại trừ chính tiến trình soak.sh / awk.
  ps -eo pid=,pcpu=,rss=,comm=,args= 2>/dev/null | awk -v self_pid="$$" '
    {
      pid = $1
      cpu = $2 + 0
      rss = $3 + 0
      comm = $4
      $1 = ""; $2 = ""; $3 = ""; $4 = ""
      args = $0
      if (pid == self_pid) next
      if (comm == "awk" || comm == "soak.sh") next

      lcomm = tolower(comm)
      largs = tolower(args)

      if (lcomm ~ /^liva-cup-bridge/ || largs ~ /(^|[[:space:]\/])liva-cup-bridge([[:space:]]|$)/) {
        br_cpu += cpu
        br_rss += rss
      } else if (lcomm ~ /^chrom(ium|e)/ || largs ~ /(^|[[:space:]\/])chrom(ium|ium-browser|e)([[:space:]]|$)/) {
        ch_cpu += cpu
        ch_rss += rss
      }
    }
    END {
      printf "%.1f %d %.1f %d\n", ch_cpu + 0, ch_rss + 0, br_cpu + 0, br_rss + 0
    }
  '
}

SUMMARY_PRINTED=0
ANY_THROTTLE_OR_UV=0

print_summary() {
  if [[ "$SUMMARY_PRINTED" -eq 1 ]]; then
    return 0
  fi
  SUMMARY_PRINTED=1

  local summary_out
  summary_out="$(awk -F',' '
    function p95(arr, n,   i, j, tmp, idx) {
      if (n <= 0) return 0
      # Insertion sort (N ~ 180)
      for (i = 2; i <= n; i++) {
        tmp = arr[i]
        j = i - 1
        while (j >= 1 && arr[j] > tmp) {
          arr[j + 1] = arr[j]
          j--
        }
        arr[j + 1] = tmp
      }
      idx = int((n * 95 + 99) / 100)
      if (idx < 1) idx = 1
      if (idx > n) idx = n
      return arr[idx]
    }
    NR == 1 { next }
    {
      n++
      temp = $3 + 0
      if (n == 1 || temp > max_temp) max_temp = temp
      if (n == 1 || temp < min_temp) min_temp = temp
      sum_temp += temp

      if ($5 + 0)  uv_now = 1
      if ($6 + 0)  cap_now = 1
      if ($7 + 0)  thr_now = 1
      if ($8 + 0)  soft_now = 1
      if ($9 + 0)  uv_occ = 1
      if ($10 + 0) cap_occ = 1
      if ($11 + 0) thr_occ = 1
      if ($12 + 0) soft_occ = 1

      ch_cpu[n] = $13 + 0
      if ($14 + 0 > max_ch_rss) max_ch_rss = $14 + 0
      br_cpu[n] = $15 + 0
      if ($16 + 0 > max_br_rss) max_br_rss = $16 + 0

      avail = $17 + 0
      if (n == 1 || avail < min_avail) min_avail = avail

      if ($19 != "" && $19 != "NA") {
        v3d = $19 + 0
        v3d_n++
        if (v3d_n == 1 || v3d < min_v3d) min_v3d = v3d
        if (v3d_n == 1 || v3d > max_v3d) max_v3d = v3d
        sum_v3d += v3d
      }
      if ($20 != "" && $20 != "NA") {
        pmic = $20 + 0
        pmic_n++
        if (pmic_n == 1 || pmic < min_pmic) min_pmic = pmic
        if (pmic_n == 1 || pmic > max_pmic) max_pmic = pmic
        sum_pmic += pmic
      }
    }
    END {
      if (n == 0) {
        print "SAMPLES=0"
        print "ANY_FLAG=0"
        exit 0
      }
      any_uv = (uv_now || uv_occ) ? 1 : 0
      any_thr = (cap_now || thr_now || soft_now || cap_occ || thr_occ || soft_occ) ? 1 : 0
      any_flag = (any_uv || any_thr) ? 1 : 0

      flags = ""
      if (uv_now)   flags = flags " under_voltage_now(bit0)"
      if (cap_now)  flags = flags " arm_freq_capped_now(bit1)"
      if (thr_now)  flags = flags " throttled_now(bit2)"
      if (soft_now) flags = flags " soft_temp_limit_now(bit3)"
      if (uv_occ)   flags = flags " under_voltage_occurred(bit16)"
      if (cap_occ)  flags = flags " arm_freq_capped_occurred(bit17)"
      if (thr_occ)  flags = flags " throttled_occurred(bit18)"
      if (soft_occ) flags = flags " soft_temp_limit_occurred(bit19)"
      if (flags == "") flags = " none"

      printf "SAMPLES=%d\n", n
      printf "MIN_TEMP=%.1f\n", min_temp
      printf "AVG_TEMP=%.1f\n", sum_temp / n
      printf "MAX_TEMP=%.1f\n", max_temp
      if (pmic_n > 0) {
        printf "PMIC_SUMMARY=%.1f°C / %.1f°C / %.1f°C\n", min_pmic, sum_pmic / pmic_n, max_pmic
      } else {
        print "PMIC_SUMMARY=NA"
      }
      if (v3d_n > 0) {
        printf "V3D_SUMMARY=%.1f / %.1f / %.1f MHz\n", min_v3d, sum_v3d / v3d_n, max_v3d
      } else {
        print "V3D_SUMMARY=NA"
      }
      printf "ANY_UV=%d\n", any_uv
      printf "ANY_THR=%d\n", any_thr
      printf "ANY_FLAG=%d\n", any_flag
      printf "FLAGS=%s\n", substr(flags, 2)
      printf "P95_CH_CPU=%.1f\n", p95(ch_cpu, n)
      printf "MAX_CH_RSS_MIB=%.1f\n", max_ch_rss / 1024.0
      printf "P95_BR_CPU=%.1f\n", p95(br_cpu, n)
      printf "MAX_BR_RSS_MIB=%.1f\n", max_br_rss / 1024.0
      printf "MIN_AVAIL_MIB=%d\n", min_avail
    }
  ' "$OUT_CSV")"

  local samples=0 min_temp=0 avg_temp=0 max_temp=0 pmic_summary="NA" v3d_summary="NA"
  local any_uv=0 any_thr=0 any_flag=0 flags="none"
  local p95_ch=0 max_ch_mib=0 p95_br=0 max_br_mib=0 min_avail=0
  while IFS='=' read -r k v; do
    case "$k" in
      SAMPLES) samples="$v" ;;
      MIN_TEMP) min_temp="$v" ;;
      AVG_TEMP) avg_temp="$v" ;;
      MAX_TEMP) max_temp="$v" ;;
      PMIC_SUMMARY) pmic_summary="$v" ;;
      V3D_SUMMARY) v3d_summary="$v" ;;
      ANY_UV) any_uv="$v" ;;
      ANY_THR) any_thr="$v" ;;
      ANY_FLAG) any_flag="$v" ;;
      FLAGS) flags="$v" ;;
      P95_CH_CPU) p95_ch="$v" ;;
      MAX_CH_RSS_MIB) max_ch_mib="$v" ;;
      P95_BR_CPU) p95_br="$v" ;;
      MAX_BR_RSS_MIB) max_br_mib="$v" ;;
      MIN_AVAIL_MIB) min_avail="$v" ;;
    esac
  done <<<"$summary_out"

  ANY_THROTTLE_OR_UV="$any_flag"

  echo ""
  echo "========================================================================"
  echo "TÓM TẮT ĐO BỀN NHIỆT & TẢI CỐC LYRA (soak.sh)"
  echo "========================================================================"
  echo "Tệp CSV                      : $OUT_CSV"
  echo "Số mẫu đã ghi                : $samples / $TOTAL_SAMPLES (chu kỳ ${INTERVAL}s)"
  echo "Nhiệt độ SoC (min/avg/max)   : ${min_temp}°C / ${avg_temp}°C / ${max_temp}°C"
  echo "Nhiệt độ PMIC (min/avg/max)  : ${pmic_summary}"
  echo "Xung GPU V3D (min/avg/max)   : ${v3d_summary}"
  if [[ "$any_flag" -eq 1 ]]; then
    echo "Cảnh báo throttle/under-volt : CÓ — KHÔNG ĐẠT 0x0 (under_voltage=${any_uv}, throttle=${any_thr}; bit: ${flags})"
  else
    echo "Cảnh báo throttle/under-volt : KHÔNG (get_throttled=0x0 suốt lượt đo)"
  fi
  echo "chromium p95 %CPU / max RSS  : ${p95_ch}% / ${max_ch_mib} MiB"
  echo "bridge   p95 %CPU / max RSS  : ${p95_br}% / ${max_br_mib} MiB"
  echo "RAM khả dụng thấp nhất       : ${min_avail} MiB"
  echo "========================================================================"
}

# shellcheck disable=SC2317
on_interrupt() {
  echo ""
  echo "[warn] Nhận tín hiệu dừng sớm; in tóm tắt các mẫu đã thu thập."
  print_summary
  exit 130
}
trap on_interrupt INT TERM

echo "[soak] Bắt đầu đo bền: ${TOTAL_SAMPLES} mẫu (minutes=${MINUTES}, interval=${INTERVAL}s) -> ${OUT_CSV}"

for ((idx = 1; idx <= TOTAL_SAMPLES; idx++)); do
  ts_utc="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  temp_c="$(read_temp_c)"
  if [[ -z "$temp_c" ]]; then
    echo "[error] Không đọc được nhiệt độ từ 'vcgencmd measure_temp' ở mẫu $idx" >&2
    exit 1
  fi

  thr_hex="$(read_throttled_hex)"
  if [[ -z "$thr_hex" ]]; then
    echo "[error] Không đọc được cờ throttle từ 'vcgencmd get_throttled' ở mẫu $idx" >&2
    exit 1
  fi

  thr_val=$((thr_hex))
  uv_now=$(( (thr_val & 0x1) != 0 ? 1 : 0 ))
  cap_now=$(( (thr_val & 0x2) != 0 ? 1 : 0 ))
  thr_now=$(( (thr_val & 0x4) != 0 ? 1 : 0 ))
  soft_now=$(( (thr_val & 0x8) != 0 ? 1 : 0 ))
  uv_occ=$(( (thr_val & 0x10000) != 0 ? 1 : 0 ))
  cap_occ=$(( (thr_val & 0x20000) != 0 ? 1 : 0 ))
  thr_occ=$(( (thr_val & 0x40000) != 0 ? 1 : 0 ))
  soft_occ=$(( (thr_val & 0x80000) != 0 ? 1 : 0 ))

  v3d_mhz="$(read_v3d_clock_mhz)"
  pmic_c="$(read_pmic_temp_c)"

  read -r ch_cpu ch_rss br_cpu br_rss <<<"$(read_proc_stats)"
  read -r mem_avail mem_free <<<"$(read_mem_mib)"

  printf '%s,%d,%s,%s,%d,%d,%d,%d,%d,%d,%d,%d,%s,%s,%s,%s,%s,%s,%s,%s\n' \
    "$ts_utc" "$idx" "$temp_c" "$thr_hex" \
    "$uv_now" "$cap_now" "$thr_now" "$soft_now" \
    "$uv_occ" "$cap_occ" "$thr_occ" "$soft_occ" \
    "$ch_cpu" "$ch_rss" "$br_cpu" "$br_rss" \
    "$mem_avail" "$mem_free" "$v3d_mhz" "$pmic_c" >>"$OUT_CSV"

  printf '[soak %3d/%d] %s temp=%sC pmic=%sC v3d=%sMHz thr=%s chromium=%s%%(%sKiB) bridge=%s%%(%sKiB) mem_avail=%sMiB\n' \
    "$idx" "$TOTAL_SAMPLES" "$ts_utc" "$temp_c" "$pmic_c" "$v3d_mhz" "$thr_hex" \
    "$ch_cpu" "$ch_rss" "$br_cpu" "$br_rss" "$mem_avail"

  if [[ "$idx" -lt "$TOTAL_SAMPLES" ]]; then
    sleep "$INTERVAL"
  fi
done

print_summary

if [[ "$FAIL_ON_THROTTLE" -eq 1 && "$ANY_THROTTLE_OR_UV" -ne 0 ]]; then
  echo "[FAIL] Phát hiện cờ throttle/under-voltage (--fail-on-throttle)." >&2
  exit 3
fi

exit 0
