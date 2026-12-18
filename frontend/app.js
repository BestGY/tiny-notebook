/**
 * 小小记录本 - 前端逻辑
 * 通过 Tauri IPC 与 Rust 后端通信
 */
const { invoke } = window.__TAURI__.core;

// ── 状态 ──────────────────────────────────────────────
const state = {
  screen: 'setup',
  text: '',
  savedText: '',
  dirty: false,
  lastModified: null,
  autoLockTimer: null,
  autoLockRemaining: 300,
  saveTimer: null,
  lockoutTimer: null,
  clipboardTimer: null,
  searchMatches: [],
  searchIdx: -1,
  searchOpen: false,
};

// ── DOM 引用 ──────────────────────────────────────────
const $ = (id) => document.getElementById(id);
const setupPw = $('setup-pw');
const setupConfirm = $('setup-confirm');
const setupBackup = $('setup-backup');
const setupMsg = $('setup-msg');
const strBar = $('setup-str-bar');
const strHint = $('setup-str-hint');
const unlockPw = $('unlock-pw');
const unlockMsg = $('unlock-msg');
const editorText = $('editor-text');
const saveStatus = $('save-status');
const charCount = $('char-count');
const editorModified = $('editor-modified');
const autoLockWarn = $('auto-lock-warn');

// ── 主题切换 ──────────────────────────────────────────
const THEMES = [
  { id: 'dark', name: '深色' },
  { id: 'light', name: '浅色' },
  { id: 'warm', name: '暖色' },
  { id: 'contrast', name: '高对比' },
];

function applyTheme(themeId) {
  if (themeId === 'dark') {
    document.documentElement.removeAttribute('data-theme');
  } else {
    document.documentElement.setAttribute('data-theme', themeId);
  }
  try { localStorage.setItem('pwbook-theme', themeId); } catch(e) {}
}

function cycleTheme() {
  let current = 'dark';
  try { current = localStorage.getItem('pwbook-theme') || 'dark'; } catch(e) {}
  const idx = THEMES.findIndex(t => t.id === current);
  const next = THEMES[(idx + 1) % THEMES.length];
  applyTheme(next.id);
  toast(`主题：${next.name}`, 'info', 1500);
}

// 启动时恢复主题
(function restoreTheme() {
  try {
    const saved = localStorage.getItem('pwbook-theme');
    if (saved) applyTheme(saved);
  } catch(e) {}
})();

$('btn-theme').addEventListener('click', cycleTheme);

// ── 失焦模糊（隐私保护）────────────────────────────────
const privacyOverlay = $('privacy-overlay');

window.addEventListener('blur', () => {
  if (state.screen === 'editor') {
    privacyOverlay.classList.add('visible');
  }
});
window.addEventListener('focus', () => {
  privacyOverlay.classList.remove('visible');
});
privacyOverlay.addEventListener('click', () => {
  privacyOverlay.classList.remove('visible');
  editorText.focus();
});

// ── 屏幕切换 ──────────────────────────────────────────
function showScreen(name) {
  document.querySelectorAll('.screen').forEach(s => s.classList.remove('active'));
  $('screen-' + name).classList.add('active');
  state.screen = name;
}

// ── 初始化 ────────────────────────────────────────────
async function init() {
  try {
    // 获取路径信息
    const info = await invoke('get_app_info');
    $('portable-badge').style.display = '';
    $('portable-badge').textContent = '数据';
    $('portable-badge').title = '密码库: ' + info.vault_path + '\n备份: ' + info.backup_path;

    const exists = await invoke('vault_exists');
    if (exists) {
      showScreen('unlock');
      unlockPw.focus();
      // 检查是否处于锁定状态
      checkThrottle();
    } else {
      showScreen('setup');
      setupPw.focus();
    }
  } catch (e) {
    console.error('init error:', e);
    showScreen('setup');
    setupPw.focus();
  }
}

// ── 设置页 ────────────────────────────────────────────
setupPw.addEventListener('input', () => {
  const pw = setupPw.value;
  const len = pw.length;
  if (len === 0) {
    strBar.style.width = '0';
    strHint.textContent = '';
    return;
  }
  if (len < 8) {
    strBar.style.width = '20%';
    strBar.style.background = 'var(--danger)';
    strHint.textContent = `密码太短，至少需要 8 位（当前 ${len} 位）`;
    strHint.style.color = 'var(--danger)';
  } else if (len < 12) {
    strBar.style.width = '50%';
    strBar.style.background = 'var(--warn)';
    strHint.textContent = `建议 12 位以上更安全（当前 ${len} 位）`;
    strHint.style.color = 'var(--warn)';
  } else if (len < 16) {
    strBar.style.width = '75%';
    strBar.style.background = 'var(--primary)';
    strHint.textContent = '密码强度符合要求';
    strHint.style.color = 'var(--success)';
  } else {
    strBar.style.width = '100%';
    strBar.style.background = 'var(--success)';
    strHint.textContent = '密码强度良好';
    strHint.style.color = 'var(--success)';
  }
});

$('btn-setup').addEventListener('click', doSetup);
setupConfirm.addEventListener('keydown', e => { if (e.key === 'Enter') doSetup(); });

async function doSetup() {
  const pw = setupPw.value;
  const cfm = setupConfirm.value;

  if (!pw) { setMsg(setupMsg, '请输入主密码', 'error'); return; }
  if (pw.length < 8) { setMsg(setupMsg, `主密码至少 8 位，当前 ${pw.length} 位`, 'error'); return; }
  if (pw !== cfm) { setMsg(setupMsg, '两次输入的密码不一致', 'error'); return; }
  if (!setupBackup.checked) { setMsg(setupMsg, '请勾选确认已了解需自行备份', 'error'); return; }

  const btn = $('btn-setup');
  btn.disabled = true;
  btn.textContent = '正在创建...';
  setMsg(setupMsg, '正在创建小小记录本（Argon2id 密钥派生中）...', 'success');

  try {
    await invoke('create_vault', { password: pw });
    state.text = '';
    state.savedText = '';
    state.dirty = false;
    state.lastModified = new Date();
    showScreen('editor');
    updateEditorUI();
    toast('小小记录本创建成功', 'success');
    startAutoLock();
    startAutoSave();
    editorText.focus();
  } catch (e) {
    setMsg(setupMsg, typeof e === 'string' ? e : '创建失败: ' + e, 'error');
  } finally {
    btn.disabled = false;
    btn.textContent = '创建小小记录本';
  }
}

// ── 解锁页 ────────────────────────────────────────────
$('btn-unlock').addEventListener('click', doUnlock);
unlockPw.addEventListener('keydown', e => { if (e.key === 'Enter') doUnlock(); });

async function doUnlock() {
  const pw = unlockPw.value;
  if (!pw) { setMsg(unlockMsg, '请输入主密码', 'error'); return; }

  const btn = $('btn-unlock');
  btn.disabled = true;
  btn.textContent = '解锁中...';

  try {
    const content = await invoke('unlock', { password: pw });
    state.text = content;
    state.savedText = content;
    state.dirty = false;
    state.lastModified = new Date();
    unlockPw.value = '';
    setMsg(unlockMsg, '', '');
    showScreen('editor');
    updateEditorUI();
    toast('解锁成功', 'success');
    startAutoLock();
    startAutoSave();
    editorText.focus();
    // 检查是否有备份可恢复
    checkBackup();
  } catch (e) {
    const msg = typeof e === 'string' ? e : '解锁失败';
    setMsg(unlockMsg, msg, 'error');
    unlockPw.value = '';
    unlockPw.focus();
    // 检查是否触发锁定
    if (msg.includes('锁定')) {
      startLockout();
    }
  } finally {
    btn.disabled = false;
    btn.textContent = '解锁';
  }
}

async function checkThrottle() {
  try {
    const status = await invoke('get_throttle_status');
    if (status.locked) {
      startLockout();
    }
  } catch (e) { /* ignore */ }
}

function startLockout() {
  const lockoutDiv = $('unlock-lockout');
  const timerSpan = $('lockout-timer');
  lockoutDiv.style.display = 'block';
  $('btn-unlock').disabled = true;

  clearInterval(state.lockoutTimer);
  state.lockoutTimer = setInterval(async () => {
    try {
      const status = await invoke('get_throttle_status');
      if (!status.locked) {
        clearInterval(state.lockoutTimer);
        lockoutDiv.style.display = 'none';
        $('btn-unlock').disabled = false;
        setMsg(unlockMsg, '锁定已解除，请重新输入主密码', 'success');
        return;
      }
      timerSpan.textContent = fmtCountdown(status.remaining_seconds);
      setMsg(unlockMsg, `已锁定，请等待 ${fmtCountdown(status.remaining_seconds)}`, 'error');
    } catch (e) { /* ignore */ }
  }, 1000);
}

// ── 编辑器 ────────────────────────────────────────────
editorText.addEventListener('input', () => {
  const newText = editorText.value;
  if (newText !== state.savedText) {
    state.dirty = true;
    state.text = newText;
    saveStatus.className = 'unsaved';
    saveStatus.innerHTML = '<span>●</span> 未保存';
  } else {
    state.dirty = false;
    saveStatus.className = 'saved';
    saveStatus.innerHTML = '<span>✓</span> 已保存';
  }
  charCount.textContent = `字符数：${newText.length}`;
  resetAutoLock();
});

editorText.addEventListener('keydown', resetAutoLock);
editorText.addEventListener('click', resetAutoLock);
document.addEventListener('mousemove', () => {
  if (state.screen === 'editor') resetAutoLock();
});

// 复制即清（R9）
editorText.addEventListener('copy', scheduleClipboardClear);
editorText.addEventListener('cut', scheduleClipboardClear);

function scheduleClipboardClear() {
  clearTimeout(state.clipboardTimer);
  toast('已复制，30 秒后自动清除剪贴板', 'info');
  state.clipboardTimer = setTimeout(async () => {
    try {
      // 用空字符串覆盖剪贴板
      await navigator.clipboard.writeText('');
      toast('剪贴板已自动清除', 'success');
    } catch (e) {
      toast('剪贴板清除失败', 'warn');
    }
  }, 30000);
}

async function doSave() {
  if (!state.dirty) return;
  saveStatus.className = 'saving';
  saveStatus.innerHTML = '<span>⟳</span> 保存中...';

  try {
    const result = await invoke('save_content', { content: editorText.value });
    if (result === 'unchanged') {
      state.dirty = false;
      saveStatus.className = 'saved';
      saveStatus.innerHTML = '<span>✓</span> 已保存';
      return;
    }
    state.savedText = editorText.value;
    state.dirty = false;
    state.lastModified = new Date();
    saveStatus.className = 'saved';
    saveStatus.innerHTML = '<span>✓</span> 已保存';
    updateModifiedTime();
  } catch (e) {
    saveStatus.className = 'error';
    saveStatus.innerHTML = '<span>✗</span> 保存失败';
    toast('保存失败: ' + (typeof e === 'string' ? e : '未知错误'), 'danger');
  }
}

function startAutoSave() {
  clearInterval(state.saveTimer);
  state.saveTimer = setInterval(() => {
    if (state.dirty) doSave();
  }, 30000); // 每 30 秒自动保存
}

// 失焦保存
editorText.addEventListener('blur', () => { if (state.dirty) doSave(); });

// 窗口关闭前保存
window.addEventListener('beforeunload', () => {
  if (state.dirty) {
    // 同步调用不可用，但 Tauri 会在 drop 时处理
    invoke('save_content', { content: editorText.value }).catch(() => {});
  }
});

function updateModifiedTime() {
  editorModified.textContent = `最后修改：${fmtTime(state.lastModified)}`;
}

function updateEditorUI() {
  editorText.value = state.text;
  charCount.textContent = `字符数：${state.text.length}`;
  updateModifiedTime();
  saveStatus.className = 'saved';
  saveStatus.innerHTML = '<span>✓</span> 已保存';
}

// ── 自动锁定（5 分钟无操作）──────────────────────────
function startAutoLock() {
  state.autoLockRemaining = 300;
  clearInterval(state.autoLockTimer);
  state.autoLockTimer = setInterval(() => {
    state.autoLockRemaining--;
    if (state.autoLockRemaining <= 60 && state.autoLockRemaining > 0) {
      autoLockWarn.textContent = `${state.autoLockRemaining}s 后自动锁定`;
    } else {
      autoLockWarn.textContent = '';
    }
    if (state.autoLockRemaining <= 0) {
      doLock(true);
    }
  }, 1000);
}

function resetAutoLock() {
  state.autoLockRemaining = 300;
  autoLockWarn.textContent = '';
}

async function doLock(auto = false) {
  if (state.dirty) await doSave();

  // 调用后端清除内存
  try { await invoke('lock_vault'); } catch (e) { /* ignore */ }

  state.text = '';
  state.savedText = '';
  state.dirty = false;
  clearInterval(state.autoLockTimer);
  clearInterval(state.saveTimer);
  clearTimeout(state.clipboardTimer);
  closeSearch();

  if (auto) toast('无操作超时，已自动锁定', 'warn');
  else toast('已锁定', 'info');

  showScreen('unlock');
  unlockPw.value = '';
  unlockPw.focus();
}

$('btn-lock').addEventListener('click', () => doLock(false));

// ── 搜索 ──────────────────────────────────────────────
$('btn-search').addEventListener('click', toggleSearch);
$('btn-search-close').addEventListener('click', closeSearch);
$('btn-search-go').addEventListener('click', runSearch);
$('btn-search-next').addEventListener('click', searchNext);
$('btn-search-prev').addEventListener('click', searchPrev);
$('search-input').addEventListener('input', () => {
  // 搜索词变化时清除旧结果，Enter 将触发新搜索
  state.searchMatches = [];
  state.searchIdx = -1;
  $('search-count').textContent = '';
});
$('search-input').addEventListener('keydown', e => {
  if (e.key === 'Enter') {
    if (state.searchMatches.length > 0) {
      e.shiftKey ? searchPrev() : searchNext();
    } else {
      runSearch();
    }
  }
  if (e.key === 'ArrowDown') {
    e.preventDefault();
    searchNext();
  }
  if (e.key === 'ArrowUp') {
    e.preventDefault();
    searchPrev();
  }
  if (e.key === 'Escape') closeSearch();
});

document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key === 'f') {
    e.preventDefault();
    if (state.screen === 'editor') toggleSearch();
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 's') {
    e.preventDefault();
    if (state.screen === 'editor') {
      if (state.dirty) {
        doSave();
        toast('已保存', 'success', 1500);
      }
    }
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 'l') {
    e.preventDefault();
    if (state.screen === 'editor') doLock(false);
  }
  if (e.key === 'Escape' && state.searchOpen) closeSearch();
});

function toggleSearch() {
  if (state.searchOpen) {
    closeSearch();
  } else {
    $('search-bar').classList.add('open');
    state.searchOpen = true;
    editorText.readOnly = true; // 搜索时锁定编辑器
    $('search-input').focus();
  }
}

function closeSearch() {
  $('search-bar').classList.remove('open');
  state.searchOpen = false;
  state.searchMatches = [];
  state.searchIdx = -1;
  $('search-count').textContent = '';
  $('search-input').value = '';
  editorText.readOnly = false; // 恢复编辑
  editorText.focus();
}

function runSearch() {
  const query = $('search-input').value;
  const caseSensitive = $('search-case').checked;
  const text = editorText.value;
  state.searchMatches = [];
  state.searchIdx = -1;

  if (!query) {
    $('search-count').textContent = '';
    return;
  }

  const t = caseSensitive ? text : text.toLowerCase();
  const q = caseSensitive ? query : query.toLowerCase();

  let pos = 0;
  while (true) {
    const idx = t.indexOf(q, pos);
    if (idx < 0) break;
    state.searchMatches.push({ start: idx, end: idx + query.length });
    pos = idx + 1;
  }

  const count = state.searchMatches.length;
  $('search-count').textContent = count > 0 ? `${count} 个匹配` : '无匹配';

  if (count > 0) {
    state.searchIdx = 0;
    highlightCurrent();
  }
}

function highlightCurrent() {
  if (!state.searchMatches.length) return;
  const match = state.searchMatches[state.searchIdx];

  // 滚动到匹配位置
  const textBefore = editorText.value.substring(0, match.start);
  const lines = textBefore.split('\n');
  const lineHeight = parseFloat(getComputedStyle(editorText).lineHeight) || 24.5;
  editorText.scrollTop = Math.max(0, (lines.length - 3) * lineHeight);

  $('search-count').textContent = `${state.searchIdx + 1} / ${state.searchMatches.length}`;

  editorText.focus();
  editorText.setSelectionRange(match.start, match.end);
}

function searchNext() {
  if (!state.searchMatches.length) return;
  state.searchIdx = (state.searchIdx + 1) % state.searchMatches.length;
  highlightCurrent();
}

function searchPrev() {
  if (!state.searchMatches.length) return;
  state.searchIdx = (state.searchIdx - 1 + state.searchMatches.length) % state.searchMatches.length;
  highlightCurrent();
}

// ── 密码显示切换 ──────────────────────────────────────
document.querySelectorAll('.pw-toggle').forEach(btn => {
  btn.addEventListener('click', () => {
    const inputId = btn.getAttribute('data-toggle');
    const input = $(inputId);
    input.type = input.type === 'password' ? 'text' : 'password';
  });
});

// ── Toast ─────────────────────────────────────────────
function toast(msg, type = 'info', duration = 3000) {
  const container = $('toast-container');
  const el = document.createElement('div');
  el.className = `toast ${type}`;
  el.innerHTML = `<span class="dot"></span>${msg}`;
  container.appendChild(el);
  setTimeout(() => {
    el.classList.add('out');
    setTimeout(() => el.remove(), 300);
  }, duration);
}

// ── 工具函数 ──────────────────────────────────────────
function setMsg(el, text, type) {
  el.textContent = text;
  el.className = 'msg ' + (type || '');
}

function fmtTime(d) {
  if (!d) return '--';
  const pad = n => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth()+1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function fmtCountdown(secs) {
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${String(m).padStart(2,'0')}:${String(s).padStart(2,'0')}`;
}

// ── 备份恢复 ──────────────────────────────────────────
async function checkBackup() {
  try {
    const exists = await invoke('has_backup');
    $('btn-restore').style.display = exists ? '' : 'none';
  } catch (e) { /* ignore */ }
}

$('btn-restore').addEventListener('click', async () => {
  if (!confirm('确定要从上次备份恢复吗？当前未保存的内容将被覆盖。')) return;
  try {
    const content = await invoke('restore_backup');
    state.text = content;
    state.savedText = content;
    state.dirty = false;
    editorText.value = content;
    charCount.textContent = `字符数：${content.length}`;
    saveStatus.className = 'saved';
    saveStatus.innerHTML = '<span>✓</span> 已保存';
    toast('已从备份恢复', 'success');
  } catch (e) {
    toast(typeof e === 'string' ? e : '恢复失败', 'danger');
  }
});

// ── 迁移包 ──────────────────────────────────────────
const migrationModal = $('migration-modal');
const migrationPw = $('migration-pw');
const migrationPwConfirm = $('migration-pw-confirm');
const migrationMsg = $('migration-modal-msg');
let migrationMode = 'export'; // 'export' | 'import'
let migrationFilePath = '';   // import 时选中的文件路径

function showMigrationModal(mode) {
  migrationMode = mode;
  migrationPw.value = '';
  migrationPwConfirm.value = '';
  setMsg(migrationMsg, '', '');

  if (mode === 'export') {
    $('migration-modal-title').textContent = '设置迁移密码';
    $('migration-modal-desc').textContent = '迁移密码用于加密迁移包，至少 8 位。导入到新电脑时需要输入此密码。';
    $('migration-confirm-group').style.display = '';
    $('btn-migration-confirm').textContent = '导出';
  } else {
    $('migration-modal-title').textContent = '输入迁移密码';
    $('migration-modal-desc').textContent = '请输入导出迁移包时设置的密码，用于解密迁移包。';
    $('migration-confirm-group').style.display = 'none';
    $('btn-migration-confirm').textContent = '导入';
  }

  migrationModal.style.display = 'flex';
  setTimeout(() => migrationPw.focus(), 50);
}

function hideMigrationModal() {
  migrationModal.style.display = 'none';
}

$('btn-migration-cancel').addEventListener('click', hideMigrationModal);
migrationModal.addEventListener('click', e => {
  if (e.target === migrationModal) hideMigrationModal();
});
migrationPwConfirm.addEventListener('keydown', e => {
  if (e.key === 'Enter') $('btn-migration-confirm').click();
});
migrationPw.addEventListener('keydown', e => {
  if (e.key === 'Enter' && migrationMode === 'import') $('btn-migration-confirm').click();
});

// 导出迁移包
$('btn-export-migration').addEventListener('click', () => {
  showMigrationModal('export');
});

// 导入迁移包
$('btn-import-migration').addEventListener('click', async () => {
  try {
    const { open } = window.__TAURI__.dialog;
    const selected = await open({
      title: '选择迁移包文件',
      filters: [{ name: '迁移包', extensions: ['pwpack'] }],
      multiple: false,
    });
    if (!selected) return; // 用户取消
    migrationFilePath = selected;
    showMigrationModal('import');
  } catch (e) {
    toast('打开文件对话框失败', 'danger');
  }
});

// 确认按钮
$('btn-migration-confirm').addEventListener('click', async () => {
  const pw = migrationPw.value;

  if (migrationMode === 'export') {
    const cfm = migrationPwConfirm.value;
    if (pw.length < 8) { setMsg(migrationMsg, '迁移密码至少 8 位', 'error'); return; }
    if (pw !== cfm) { setMsg(migrationMsg, '两次输入的密码不一致', 'error'); return; }

    // 打开保存对话框
    try {
      const { save } = window.__TAURI__.dialog;
      const savePath = await save({
        title: '保存迁移包',
        defaultPath: '小小记录本_迁移包.pwpack',
        filters: [{ name: '迁移包', extensions: ['pwpack'] }],
      });
      if (!savePath) { hideMigrationModal(); return; } // 用户取消

      $('btn-migration-confirm').disabled = true;
      $('btn-migration-confirm').textContent = '加密中...';
      setMsg(migrationMsg, '正在加密打包（Argon2id 密钥派生中）...', 'success');

      const result = await invoke('export_migration_package', {
        password: pw,
        savePath: savePath,
      });
      hideMigrationModal();
      toast('迁移包导出成功', 'success');
    } catch (e) {
      setMsg(migrationMsg, typeof e === 'string' ? e : '导出失败', 'error');
    } finally {
      $('btn-migration-confirm').disabled = false;
      $('btn-migration-confirm').textContent = '导出';
    }
  } else {
    // import
    if (!pw) { setMsg(migrationMsg, '请输入迁移密码', 'error'); return; }

    try {
      $('btn-migration-confirm').disabled = true;
      $('btn-migration-confirm').textContent = '解密中...';
      setMsg(migrationMsg, '正在解密迁移包（Argon2id 密钥派生中）...', 'success');

      const result = await invoke('import_migration_package', {
        password: pw,
        packagePath: migrationFilePath,
      });
      hideMigrationModal();
      toast(result, 'success', 5000);
      // 导入成功后刷新界面状态
      const exists = await invoke('vault_exists');
      if (exists) {
        showScreen('unlock');
        unlockPw.focus();
        setMsg(unlockMsg, '迁移完成，请输入原主密码解锁', 'success');
      }
    } catch (e) {
      setMsg(migrationMsg, typeof e === 'string' ? e : '导入失败', 'error');
    } finally {
      $('btn-migration-confirm').disabled = false;
      $('btn-migration-confirm').textContent = '导入';
    }
  }
});

// ── 启动 ──────────────────────────────────────────────
init();
