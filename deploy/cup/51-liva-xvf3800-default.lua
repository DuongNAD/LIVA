-- Quy tắc WirePlumber 0.4.x (Debian / Raspberry Pi OS Bookworm: wireplumber 0.4.13-1)
-- Tự động ưu tiên ReSpeaker XVF3800 USB làm Audio Sink và Audio Source mặc định (Thẻ K6, QD-CUP-SPEAKER).
--
-- Cài đặt tại: /etc/wireplumber/main.lua.d/51-liva-xvf3800-default.lua
-- Thứ tự nạp WirePlumber 0.4: 30-alsa-monitor.lua -> 50-alsa-config.lua -> 51-liva-xvf3800-default.lua -> 90-enable-all.lua.
--
-- Công thức ưu tiên mặc định trong /usr/share/wireplumber/scripts/monitors/alsa.lua (0.4.13):
--   - Playback (Audio/Sink)  mặc định: tối đa 1009 (1000 + 9 cho analog-*)
--   - Capture  (Audio/Source) mặc định: tối đa 2009 (1000 + 1000 + 9 cho analog-*)
-- Do đó gán priority.session / priority.driver = 2500 cho Sink và 3000 cho Source của XVF3800
-- để luôn thắng cổng HDMI (vc4hdmi) và ngõ âm thanh onboard.
--
-- Lưu ý: nếu trước đó người dùng từng ghim thủ công thiết bị khác bằng `wpctl set-default`,
-- hãy chạy `wpctl clear-default && systemctl --user restart wireplumber` để WirePlumber chọn lại theo độ ưu tiên.

table.insert(alsa_monitor.rules, {
  matches = {
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.name", "matches", "alsa_output.*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.name", "matches", "alsa_output.*xvf3800*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.name", "matches", "alsa_output.*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.name", "matches", "alsa_output.*ReSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "api.alsa.card.name", "matches", "*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "api.alsa.card.name", "matches", "*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "api.alsa.card.name", "matches", "*ReSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.description", "matches", "*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.description", "matches", "*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Sink" },
      { "node.description", "matches", "*ReSpeaker*" },
    },
  },
  apply_properties = {
    ["priority.driver"] = 2500,
    ["priority.session"] = 2500,
  },
})

table.insert(alsa_monitor.rules, {
  matches = {
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.name", "matches", "alsa_input.*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.name", "matches", "alsa_input.*xvf3800*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.name", "matches", "alsa_input.*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.name", "matches", "alsa_input.*ReSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "api.alsa.card.name", "matches", "*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "api.alsa.card.name", "matches", "*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "api.alsa.card.name", "matches", "*ReSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.description", "matches", "*XVF3800*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.description", "matches", "*reSpeaker*" },
    },
    {
      { "media.class", "equals", "Audio/Source" },
      { "node.description", "matches", "*ReSpeaker*" },
    },
  },
  apply_properties = {
    ["priority.driver"] = 3000,
    ["priority.session"] = 3000,
  },
})
