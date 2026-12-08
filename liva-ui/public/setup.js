const $ = (id) => document.getElementById(id)
const co = (n) => {
  if (n >= 1024 ** 3) return (n / 1024 ** 3).toFixed(2) + ' GB'
  if (n >= 1024 ** 2) return (n / 1024 ** 2).toFixed(1) + ' MB'
  return (n / 1024).toFixed(0) + ' KB'
}

const coTocDo = (bytesPerSec) => {
  if (typeof bytesPerSec !== 'number' || !Number.isFinite(bytesPerSec) || bytesPerSec < 0) {
    return null
  }
  if (bytesPerSec === 0) return '0 KB/s'
  if (bytesPerSec >= 1024 ** 3) return (bytesPerSec / 1024 ** 3).toFixed(2) + ' GB/s'
  if (bytesPerSec >= 1024 ** 2) return (bytesPerSec / 1024 ** 2).toFixed(1) + ' MB/s'
  if (bytesPerSec >= 1024) return (bytesPerSec / 1024).toFixed(0) + ' KB/s'
  return Math.round(bytesPerSec) + ' B/s'
}

const dinhDangEta = (etaSeconds) => {
  if (typeof etaSeconds !== 'number' || !Number.isFinite(etaSeconds) || etaSeconds < 0) {
    return null
  }
  const tongGiay = Math.round(etaSeconds)
  if (tongGiay < 60) return tongGiay + ' giây'
  if (tongGiay < 3600) {
    const phut = Math.floor(tongGiay / 60)
    const giay = tongGiay % 60
    return giay > 0 ? phut + ' phút ' + giay + ' giây' : phut + ' phút'
  }
  const gio = Math.floor(tongGiay / 3600)
  const phut = Math.floor((tongGiay % 3600) / 60)
  return phut > 0 ? gio + ' giờ ' + phut + ' phút' : gio + ' giờ'
}

const chuoiTocDoVaEta = (p) => {
  const coTruongTocDo =
    typeof p.speed_bytes_per_sec === 'number' && Number.isFinite(p.speed_bytes_per_sec)
  const coTruongEta = Object.prototype.hasOwnProperty.call(p, 'eta_seconds')
  if (!coTruongTocDo && !coTruongEta) return ''

  const phan = []
  const tocDoText = coTruongTocDo ? coTocDo(p.speed_bytes_per_sec) : null
  if (tocDoText) phan.push('Tốc độ: ' + tocDoText)

  const etaText = dinhDangEta(p.eta_seconds)
  if (etaText) {
    phan.push('Còn lại: ~' + etaText)
  } else {
    const khongRoTong = !(p.overall_total > 0)
    const dungYen = coTruongTocDo && p.speed_bytes_per_sec === 0
    phan.push(
      khongRoTong
        ? 'Còn lại: chưa rõ tổng dung lượng'
        : dungYen
          ? 'Còn lại: đang tính…'
          : 'Còn lại: --'
    )
  }
  return phan.join(' · ')
}

function capNhatDongTocDo(chuoi) {
  const dongTocDo = $('tiendo-tocdo')
  if (!dongTocDo) return
  dongTocDo.textContent = chuoi
  dongTocDo.hidden = !chuoi
}

const layTauri = () => window.__TAURI__
const goi = (command, payload = {}) =>
  layTauri().core.invoke('native_ipc_call', { command, payload })

const moTaProfile = (id) => {
  if (id === 'minimal') return 'Tối thiểu (minimal) — đủ chat, nghe, nói tiếng Việt, bộ nhớ & VAD'
  if (id === 'full') return 'Đầy đủ (full) — thêm nhìn màn hình, giọng VieNeu, STT Parakeet tiếng Việt & tuỳ chọn'
  return 'Gói ' + id
}

let dangTai = false
let profileDangChon = 'minimal'

function veDanhSachProfile(profiles) {
  const host = $('profile-list')
  if (!host || !Array.isArray(profiles) || !profiles.length) return

  if (!profiles.some((p) => p.id === profileDangChon)) {
    profileDangChon = profiles[0].id
  }

  host.innerHTML = profiles
    .map((p) => {
      const chon = p.id === profileDangChon ? ' checked' : ''
      const khoa = dangTai ? ' disabled' : ''
      const conThieu = p.missingBytes > 0
        ? 'cần tải thêm ~' + co(p.missingBytes) + ' (' + p.missingDownloadableFiles + '/' + p.downloadableFiles + ' file)'
        : 'đã đủ toàn bộ file tải được'
      const thuCong = p.manualFiles > 0 ? ' · ' + p.manualFiles + ' file tự chuẩn bị' : ''
      return (
        '<label class="profile-opt">' +
        '<input type="radio" name="setup-profile" value="' + p.id + '"' + chon + khoa + ' />' +
        '<div class="profile-meta">' +
        '<span class="profile-title">' + moTaProfile(p.id) + '</span>' +
        '<span class="profile-size">Tổng manifest: ~' + co(p.totalBytes) + ' · ' + conThieu + thuCong + '</span>' +
        '</div></label>'
      )
    })
    .join('')

  host.querySelectorAll('input[name="setup-profile"]').forEach((input) => {
    input.addEventListener('change', (ev) => {
      if (dangTai) return
      profileDangChon = ev.target.value
      void veTrangThai()
    })
  })
}

async function veTrangThai() {
  let st
  try {
    st = await goi('setup:status', { profile: profileDangChon })
  } catch (e) {
    $('mota').innerHTML = '<span class="loi">Không đọc được danh sách model: ' + e + '</span>'
    return
  }

  if (st.profile) {
    profileDangChon = st.profile
  }
  veDanhSachProfile(st.profiles)

  $('danhsach').innerHTML = st.groups
    .map((g) => {
      const lop = g.ready ? 'ok' : g.required ? 'thieu' : 'tuychon'
      const nhan = g.ready ? 'sẵn sàng' : g.required ? 'CHƯA CÓ' : 'chưa bật'
      const hong = !g.ready && g.broken ? '<div class="hong">' + g.broken + '</div>' : ''
      return (
        '<div class="nhom"><span class="cham ' + lop + '"></span>' +
        '<span class="ten">' + g.name + '</span>' +
        '<span class="trangthai">' + nhan + '</span></div>' + hong
      )
    })
    .join('')

  const taiDuoc = st.missing.filter((f) => f.downloadable)
  const soByte = taiDuoc.reduce((s, f) => s + f.bytes, 0)

  const canhBaoDia = $('canhbao-dia')
  const thieuChoDia = Boolean(st.disk && st.disk.enough === false)
  if (canhBaoDia) {
    if (thieuChoDia) {
      canhBaoDia.hidden = false
      canhBaoDia.textContent =
        st.disk.warning || 'Không đủ chỗ trống trên ổ đĩa để tải gói mô hình này.'
    } else {
      canhBaoDia.hidden = true
      canhBaoDia.textContent = ''
    }
  }

  if (!st.missing.length) {
    $('mota').textContent = 'Đã đủ model cho gói ' + profileDangChon + '. LIVA dùng được ngay.'
    $('tai').disabled = true
    $('tai').textContent = 'Đã đủ model'
    $('bo').textContent = 'Đóng'
  } else if (st.blocking) {
    $('mota').textContent =
      'LIVA còn thiếu model bắt buộc. Ứng dụng vẫn mở để bạn tải lại; các năng lực ghi ở nhóm thiếu chưa dùng được.'
  } else {
    $('mota').textContent =
      'Model bắt buộc đã đủ. Phần còn thiếu của gói ' + profileDangChon + ' là tính năng tuỳ chọn.'
  }

  if (taiDuoc.length && !dangTai) {
    $('tai').disabled = thieuChoDia
    $('tai').textContent = 'Tải ' + taiDuoc.length + ' file gói ' + profileDangChon + ' (~' + co(soByte) + ')'
  } else if (!taiDuoc.length && !dangTai) {
    $('tai').disabled = true
  }

  const tuTay = st.missing.filter((f) => !f.downloadable)
  $('ghichu').textContent = tuTay.length
    ? tuTay.length + ' file phải tự chuẩn bị (không có nguồn tải công khai).'
    : ''

  try {
    const p = await goi('setup:paths')
    const freeNote = st.disk && typeof st.disk.resourceFreeBytes === 'number'
      ? '\nỔ còn trống: ' + co(st.disk.resourceFreeBytes)
      : ''
    $('duongdan').textContent =
      'Model     : ' + p.resourceRoot + '\n' +
      'Model LLM : ' + p.llmDir + '\n' +
      'Dữ liệu   : ' + p.dataDir + '\n' +
      'Cấu hình  : ' + p.configFile + freeNote
  } catch { /* không quan trọng bằng phần trên */ }
}

function khoaChonProfile(khoa) {
  const host = $('profile-list')
  if (!host) return
  host.querySelectorAll('input[name="setup-profile"]').forEach((input) => {
    input.disabled = khoa
  })
}

async function huyTai() {
  const btnHuy = $('huy')
  if (btnHuy) {
    btnHuy.disabled = true
    btnHuy.textContent = 'Đang huỷ…'
  }
  try {
    await goi('setup:fetch', { cancel: true })
  } catch (e) {
    $('tiendo').textContent = 'Không gửi được lệnh huỷ: ' + e
  }
}

async function tai() {
  dangTai = true
  $('tai').disabled = true
  khoaChonProfile(true)
  const btnHuy = $('huy')
  if (btnHuy) {
    btnHuy.hidden = false
    btnHuy.disabled = false
    btnHuy.textContent = 'Huỷ tải'
  }
  $('khoitai').hidden = false
  capNhatDongTocDo('')
  $('mota').textContent =
    'Đang tải gói ' + profileDangChon + '. Có thể đóng cửa sổ hoặc bấm Huỷ tải — phần đã tải được giữ lại để nối tiếp.'

  const tauri = layTauri()
  const reqId = 'setup-' + Date.now()
  const un = await tauri.event.listen('ipc-stream:' + reqId, (ev) => {
    const d = ev.payload && ev.payload.data
    if (!d || !d.progress) return
    const p = d.progress
    const pt = p.overall_total ? (p.overall_downloaded / p.overall_total) * 100 : 0
    $('thanh').value = pt
    const tongStr = p.overall_total > 0 ? ' / ' + co(p.overall_total) : ''
    $('tiendo').textContent =
      '[' + p.index + '/' + p.total_files + '] ' + p.dest +
      ' — ' + co(p.overall_downloaded) + tongStr
    capNhatDongTocDo(chuoiTocDoVaEta(p))
  })

  try {
    const kq = await tauri.core.invoke('native_ipc_call_stream', {
      command: 'setup:fetch',
      payload: { profile: profileDangChon },
      reqId,
    })
    $('tiendo').textContent = ''
    capNhatDongTocDo('')
    if (kq && kq.cancelled) {
      $('mota').textContent = 'Đã huỷ tải. Phần dở (.dangtai) được giữ lại để lần sau nối tiếp.'
    } else if (kq && kq.failed && kq.failed.length) {
      $('mota').innerHTML =
        '<span class="loi">' + kq.failed.length +
        ' file tải hỏng. Bấm lại để tải tiếp — phần đã tải được giữ lại.</span>'
      $('tiendo').innerHTML = '<pre class="loi">' + kq.failed.join('\n') + '</pre>'
    } else {
      $('mota').textContent = 'Tải xong.'
    }
  } catch (e) {
    $('mota').innerHTML = '<span class="loi">Tải hỏng: ' + e + '</span>'
  } finally {
    un()
    dangTai = false
    capNhatDongTocDo('')
    khoaChonProfile(false)
    if (btnHuy) {
      btnHuy.hidden = true
      btnHuy.disabled = false
      btnHuy.textContent = 'Huỷ tải'
    }
    $('thanh').value = 100
    await veTrangThai()
  }
}

$('tai').addEventListener('click', tai)
if ($('huy')) {
  $('huy').addEventListener('click', huyTai)
}
$('bo').addEventListener('click', () => {
  layTauri().core.invoke('open_dashboard').catch(() => {})
  layTauri().window.getCurrentWindow().close()
})

window.__LIVA_SETUP__ = {
  veTrangThai,
  tai,
  huyTai,
  coTocDo,
  dinhDangEta,
  chuoiTocDoVaEta,
  chonProfile: (p) => {
    profileDangChon = p
  },
  getProfile: () => profileDangChon,
}

if (layTauri()) {
  void veTrangThai()
}
