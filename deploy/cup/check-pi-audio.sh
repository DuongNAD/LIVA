#!/usr/bin/env bash
set -euo pipefail

# Kiểm tra cấu hình âm thanh trên Raspberry Pi 5 cho "Lyra trong cốc" (QD-CUP-SPEAKER):
# - Loa phát mặc định (playback sink) BẮT BUỘC phải là ReSpeaker XVF3800 qua USB,
#   tuyệt đối KHÔNG rơi vào cổng HDMI (hdmi / vc4hdmi / bcm2835) vì chip XVF3800
#   chỉ khử vọng phần cứng (hardware_aec) khi chính nó phát tín hiệu tham chiếu.
# - Thiết bị thu micro cũng phải có XVF3800 USB.
#
# Cho phép giả lập đầu ra bằng biến môi trường trong kiểm thử container:
#   LIVA_AUDIO_MOCK_DEFAULT_SINK
#   LIVA_AUDIO_MOCK_CAPTURE

resolve_default_sink() {
  if [[ -n "${LIVA_AUDIO_MOCK_DEFAULT_SINK+x}" ]]; then
    printf '%s\n' "$LIVA_AUDIO_MOCK_DEFAULT_SINK"
    return 0
  fi

  if command -v wpctl >/dev/null 2>&1; then
    local wp_out
    if wp_out="$(wpctl inspect @DEFAULT_AUDIO_SINK@ 2>/dev/null)"; then
      local desc
      desc="$(printf '%s\n' "$wp_out" | awk -F'"' '/node\.description|node\.name|alsa\.card_name/ {print $2; exit}')"
      if [[ -n "$desc" ]]; then
        printf '%s\n' "$desc"
        return 0
      fi
    fi
  fi

  if command -v pactl >/dev/null 2>&1; then
    local pa_out
    if pa_out="$(pactl get-default-sink 2>/dev/null)"; then
      if [[ -n "$pa_out" ]]; then
        printf '%s\n' "$pa_out"
        return 0
      fi
    fi
  fi

  return 1
}

resolve_capture_devices() {
  if [[ -n "${LIVA_AUDIO_MOCK_CAPTURE+x}" ]]; then
    printf '%s\n' "$LIVA_AUDIO_MOCK_CAPTURE"
    return 0
  fi

  if command -v arecord >/dev/null 2>&1; then
    arecord -l 2>/dev/null || true
    return 0
  fi

  if command -v wpctl >/dev/null 2>&1; then
    wpctl status 2>/dev/null || true
    return 0
  fi

  return 1
}

matches_xvf3800() {
  local text
  text="$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')"
  [[ "$text" == *"xvf3800"* || "$text" == *"respeaker"* ]]
}

matches_hdmi_or_onboard() {
  local text
  text="$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')"
  [[ "$text" == *"hdmi"* || "$text" == *"vc4hdmi"* || "$text" == *"bcm2835"* ]]
}

DEFAULT_SINK="$(resolve_default_sink || true)"
if [[ -z "$DEFAULT_SINK" ]]; then
  echo "[LỖI] Không đọc được thiết bị phát âm thanh mặc định (thiếu wpctl/pactl hoặc PipeWire chưa chạy)." >&2
  echo "Khắc phục trên Pi: kiểm tra 'systemctl --user status pipewire wireplumber' rồi đặt sink XVF3800:" >&2
  echo "  wpctl status && wpctl set-default <SINK_ID_XVF3800>" >&2
  exit 1
fi

if matches_hdmi_or_onboard "$DEFAULT_SINK"; then
  echo "[LỖI] Thiết bị phát mặc định đang là HDMI/onboard ('$DEFAULT_SINK'), SAI chuẩn QD-CUP-SPEAKER!" >&2
  echo "Loa cốc phải xuất qua ReSpeaker XVF3800 (USB) để hardware AEC có tín hiệu tham chiếu." >&2
  echo "Khắc phục: chạy 'wpctl status' để xem ID của 'reSpeaker XVF3800', rồi chạy:" >&2
  echo "  wpctl set-default <SINK_ID_XVF3800>   (hoặc: pactl set-default-sink <TEN_SINK_XVF3800>)" >&2
  exit 1
fi

if ! matches_xvf3800 "$DEFAULT_SINK"; then
  echo "[LỖI] Thiết bị phát mặc định ('$DEFAULT_SINK') KHÔNG phải ReSpeaker XVF3800 USB." >&2
  echo "Khắc phục: cắm ReSpeaker XVF3800 qua USB và đặt làm mặc định bằng 'wpctl set-default <SINK_ID_XVF3800>'." >&2
  exit 1
fi

CAPTURE_LIST="$(resolve_capture_devices || true)"
if ! matches_xvf3800 "$CAPTURE_LIST"; then
  echo "[LỖI] Không thấy thiết bị thu micro ReSpeaker XVF3800 USB trong danh sách capture:" >&2
  printf '  %s\n' "$CAPTURE_LIST" >&2
  echo "Khắc phục: kiểm tra cáp USB-C/USB-A tới bo XVF3800 và chạy lại 'arecord -l'." >&2
  exit 1
fi

echo "[OK] Âm thanh Pi đạt chuẩn QD-CUP-SPEAKER:"
echo "  - Playback mặc định (USB): $DEFAULT_SINK"
echo "  - Capture XVF3800 USB    : đã phát hiện"
