/**
 * 小小记录本 - 前端逻辑
 * 通过 Tauri IPC 与 Rust 后端通信
 */
const { invoke } = window.__TAURI__.core;


// ── 应用内确认/输入框（替代原生 confirm/prompt，去掉 "tauri.localhost 显示"）──
function tnDialog({ message, input = null, okText = '确定', cancelText = '取消' }) {
  return new Promise(resolve => {
    const box = $('tn-dialog');
    $('tn-dialog-msg').textContent = message;
    const wrap = $('tn-dialog-input-wrap');
    const inp = $('tn-dialog-input');
    if (input === null) { wrap.style.display = 'none'; inp.value = ''; }
    else { wrap.style.display = ''; inp.value = input; }
    $('tn-dialog-ok').textContent = okText;
    $('tn-dialog-cancel').textContent = cancelText;
    box.style.display = 'flex';
    if (input !== null) setTimeout(() => { inp.focus(); inp.select(); }, 30);
    const escCap = ev => { if (ev.key === 'Escape') { ev.stopPropagation(); $('tn-dialog-cancel').click(); } };
    const done = val => {
      box.style.display = 'none';
      $('tn-dialog-ok').onclick = $('tn-dialog-cancel').onclick = null;
      box.onclick = null;
      inp.onkeydown = null;
      document.removeEventListener('keydown', escCap, true);
      resolve(val);
    };
    document.addEventListener('keydown', escCap, true);
    $('tn-dialog-ok').onclick = () => done(input === null ? true : (inp.value.trim() || null));
    $('tn-dialog-cancel').onclick = () => done(input === null ? false : null);
    box.onclick = e => { if (e.target === box) done(input === null ? false : null); };
    inp.onkeydown = e => { if (e.key === 'Enter') $('tn-dialog-ok').click(); if (e.key === 'Escape') $('tn-dialog-cancel').click(); };
  });
}
const tnConfirm = (msg, okText) => tnDialog({ message: msg, okText: okText || '确定' });
const tnPrompt = (msg, def) => tnDialog({ message: msg, input: def || '' });

// ── 设置持久化：localStorage 即时恢复 + 后端 settings.json 权威存储 ──
var _savePatchTimer = null;
var _pendingPatch = {};
function persistSettings(patch) {
  // 合并脏键：多个设置在 400ms 内先后变更时，一次性全量提交（审查 P2-4）
  Object.assign(_pendingPatch, patch);
  clearTimeout(_savePatchTimer);
  _savePatchTimer = setTimeout(() => {
    const merged = _pendingPatch;
    _pendingPatch = {};
    invoke('set_settings', { patch: merged }).catch(() => {});
  }, 400);
}

// 启动时以后端为准恢复设置；首次运行（后端无文件）则把 localStorage 旧值迁移上去
(function syncSettingsFromBackend() {
  invoke('get_settings').then(res => {
    if (!res || !res.settings) return;
    const st = res.settings;
    if (res.fresh) {
      // 迁移：老版本设置存 localStorage，后端还没有 → 推上去
      let theme = 'dark', font = fontSize, cap = true;
      try {
        theme = localStorage.getItem('pwbook-theme') || 'dark';
        const f = parseInt(localStorage.getItem('pwbook-font'), 10);
        if (f >= 12 && f <= 26) font = f;
        cap = localStorage.getItem('pwbook-capture') !== 'off';
      } catch (e) {}
      persistSettings({ theme, fontSize: font, captureProtect: cap });
      if (font !== fontSize) { fontSize = font; applyFontSize(); }
      if (theme !== (localStorage.getItem('pwbook-theme') || 'dark')) applyTheme(theme);
      if (cap !== captureOn) { captureOn = cap; renderCaptureBtn(); }
      return;
    }
    // 后端已有设置 → 权威应用
    if (st.theme) applyTheme(st.theme);
    if (st.fontSize && st.fontSize !== fontSize) { fontSize = st.fontSize; applyFontSize(); }
    if (typeof st.autoLockMinutes === 'number') {
      autoLockMinutes = st.autoLockMinutes;
      const sel = $('auto-lock-select');
      if (sel) sel.value = String(autoLockMinutes);
    }
    if (typeof st.captureProtect === 'boolean' && st.captureProtect !== captureOn) {
      captureOn = st.captureProtect;
      renderCaptureBtn();
      invoke('set_capture_protect', { enabled: captureOn }).catch(() => {});
    }
    const el = $('update-url-input');
    const savedUrl = st.updateUrl !== undefined ? st.updateUrl : (st.update_url || '');
    // 官方源地址由后端 get_settings.default_url 单一下发（债务-3），前端不再硬编码
    if (el && document.activeElement !== el) el.value = savedUrl || (res.default_url || '');
    const hint = $('update-url-hint');
    if (hint) hint.textContent = savedUrl ? '已启用远程更新源' : '默认官方源已填入，点保存或修改即启用';
  }).catch(() => {});
})();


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
  updateTimer: null,
  searchMatches: [],
  searchIdx: -1,
  searchOpen: false,
};

// ── 多标签文档模型：vault 里存整个 JSON 文档（全部标签一起加密/备份/迁移）──
let docs = { __tnote: 1, active: '', tabs: [] };

function serializeDocs() { return JSON.stringify(docs); }

// 搜索匹配（纯函数，scripts/test_frontend.js 直接测试）：
// Unicode 边界修复（效率-3）——toLowerCase 可能改变码元长度（İ→i̇），索引即失真，
// 检测到长度变化自动降级为大小写敏感，保证替换位置永远正确
function findMatches(text, query, caseSensitive) {
  const out = [];
  if (!query) return out;
  let t = caseSensitive ? text : text.toLowerCase();
  let q = caseSensitive ? query : query.toLowerCase();
  if (!caseSensitive && (t.length !== text.length || q.length !== query.length)) {
    t = text; q = query;
  }
  let pos = 0;
  while (true) {
    const idx = t.indexOf(q, pos);
    if (idx < 0) break;
    out.push({ start: idx, end: idx + query.length });
    pos = idx + 1;
  }
  return out;
}

// LOCKED 契约解析（错误码契约消费端）：后端 LOCKED:秒|文案 → {locked,secs,text}
function parseLocked(msg) {
  if (typeof msg === 'string' && msg.startsWith('LOCKED:')) {
    const bar = msg.indexOf('|');
    const secs = parseInt(msg.slice(7, bar >= 0 ? bar : undefined), 10) || 0;
    return { locked: true, secs: secs, text: bar >= 0 ? msg.slice(bar + 1) : '已锁定，请稍后重试' };
  }
  return { locked: false, text: msg };
}

function parseDocs(raw) {
  // 结构化判定（审查 P1-6）：先 JSON.parse 再验 __tnote 标记，
  // 不依赖序列化键顺序/前缀精确匹配；逐 tab 校验字段类型，坏字段补默认
  if (raw && raw.charAt(0) === '{') {
    try {
      const d = JSON.parse(raw);
      if (d && d.__tnote === 1 && Array.isArray(d.tabs) && d.tabs.length) {
        d.tabs = d.tabs.map((t, i) => ({
          id: (t && typeof t.id === 'string' && t.id) || ('t' + i + Date.now().toString(36)),
          name: (t && typeof t.name === 'string' && t.name) || ('标签' + (i + 1)),
          content: (t && typeof t.content === 'string') ? t.content : ''
        }));
        if (!d.tabs.some(t => t.id === d.active)) d.active = d.tabs[0].id;
        return d;
      }
    } catch (e) { /* 非 JSON，按旧版纯文本迁移 */ }
  }
  // 旧版单文档纯文本 → 自动迁移为"默认"标签
  return { __tnote: 1, active: 't1', tabs: [{ id: 't1', name: '默认', content: raw || '' }] };
}

function newTabId() {
  return 't' + Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
}

function activeTab() {
  return docs.tabs.find(t => t.id === docs.active) || docs.tabs[0];
}

function commitEditorToTab() {
  const t = activeTab();
  if (t) t.content = editorText.value;
}

function markDirty() {
  commitEditorToTab();
  const ser = serializeDocs();
  state.text = ser;
  state.dirty = ser !== state.savedText;
  charCount.textContent = `字符数：${editorText.value.length}`;
  if (state.dirty) {
    saveStatus.className = 'unsaved';
    saveStatus.innerHTML = '<span>●</span> 未保存';
  } else {
    saveStatus.className = 'saved';
    saveStatus.innerHTML = '<span>✓</span> 已保存';
  }
  updateTabDirty();   // 效率-2：输入路径只增量刷新脏点，不重建标签 DOM
}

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
  persistSettings({ theme: themeId });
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



// ── 字号调节（Ctrl+= / Ctrl+- / Ctrl+0，持久化）─────────
const FONT_MIN = 12, FONT_MAX = 26, FONT_DEF = 14;
let fontSize = FONT_DEF;
// 自动锁定分钟数（settings 权威，0=关闭）
let autoLockMinutes = 5;
try {
  const saved = parseInt(localStorage.getItem('pwbook-font'), 10);
  if (saved >= FONT_MIN && saved <= FONT_MAX) fontSize = saved;
} catch (e) {}

function applyFontSize() {
  editorText.style.fontSize = fontSize + 'px';
  editorText.style.lineHeight = '1.75';
  try { localStorage.setItem('pwbook-font', String(fontSize)); } catch (e) {}
  persistSettings({ fontSize });
  const lab = $('font-size-label');
  if (lab) lab.textContent = fontSize + 'px';
}
function changeFont(delta) {
  const next = Math.min(FONT_MAX, Math.max(FONT_MIN, fontSize + delta));
  if (next === fontSize) { toast(delta > 0 ? '已最大字号' : '已最小字号', 'info', 1200); return; }
  fontSize = next;
  applyFontSize();
  toast(`字号：${fontSize}px`, 'info', 1200);
}
// 启动即应用
applyFontSize();
$('btn-font-up').addEventListener('click', () => changeFont(2));
$('btn-font-down').addEventListener('click', () => changeFont(-2));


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
    const tv = $('title-version');
    if (tv && info.version) {
      tv.textContent = 'v' + info.version;
      const sep = $('title-ver-sep');
      if (sep) sep.style.display = '';
    }
    $('portable-badge').style.display = '';
    $('portable-badge').textContent = '数据';
    $('portable-badge').title = '密码库: ' + info.vault_path + '\n备份: ' + info.backup_path;

    const exists = await invoke('vault_exists');
    if (exists) {
      showScreen('unlock');
      unlockPw.focus();
      // 检查是否处于锁定状态
      checkThrottle();
      // 启动即检测更新（不必等解锁）
      checkUpdate();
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
  backendStrengthCheck(pw);
});

// 后端强度权威校验（债务-3）：本地条只是即时反馈，最终以后端黑名单/规则为准
let _strengthTimer = null;
function backendStrengthCheck(pw) {
  clearTimeout(_strengthTimer);
  if (!pw || pw.length < 8) return;
  _strengthTimer = setTimeout(async () => {
    try {
      await invoke('check_password_strength', { password: pw });
    } catch (e) {
      strBar.style.width = '20%';
      strBar.style.background = 'var(--danger)';
      strHint.textContent = typeof e === 'string' ? e : '后端校验未通过';
      strHint.style.color = 'var(--danger)';
    }
  }, 350);
}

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
    const relaxed1 = $('setup-relaxed') ? $('setup-relaxed').checked : false;
    await invoke('create_vault', { password: pw, relaxed: relaxed1 });
    if (relaxed1) toast('已用简单密码：文件被拷走时可被暴力破解，重要数据建议改用强密码', 'warn', 6000);
    docs = parseDocs('');
    editorText.value = '';
    state.text = state.savedText = '';
    state.dirty = false;
    renderTabs();
    state.lastModified = new Date();
    showScreen('editor');
    updateEditorUI();
    toast('小小记录本创建成功', 'success');
    startAutoLock();
    startAutoSave();
    startUpdateWatch();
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
    docs = parseDocs(content);
    editorText.value = activeTab() ? activeTab().content : '';
    renderTabs();
    state.text = content;
    state.savedText = serializeDocs();
    state.dirty = false;
    state.lastModified = new Date();
    unlockPw.value = '';
    setMsg(unlockMsg, '', '');
    showScreen('editor');
    updateEditorUI();
    toast('解锁成功', 'success');
    startAutoLock();
    startAutoSave();
    startUpdateWatch();
    editorText.focus();
    // 检查是否有备份可恢复
    checkBackup();
  } catch (e) {
    // 错误码契约（安全-4）：后端 LOCKED:秒|文案 → parseLocked 结构化解析
    const parsed = parseLocked(typeof e === 'string' ? e : '解锁失败');
    let msg = parsed.text;
    let locked = parsed.locked;
    setMsg(unlockMsg, msg, 'error');
    unlockPw.value = '';
    unlockPw.focus();
    if (locked) {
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

// ── 标签栏 ────────────────────────────────────────────
const tabBar = $('tab-bar');

function updateTabDirty() {
  if (!tabBar) return;
  tabBar.querySelectorAll('.tab-item').forEach(el => {
    el.classList.toggle('dirty', state.dirty && el.classList.contains('active'));
  });
}

function renderTabs() {
  if (!tabBar) return;
  tabBar.innerHTML = '';
  docs.tabs.forEach(t => {
    const el = document.createElement('div');
    el.className = 'tab-item' + (t.id === docs.active ? ' active' : '');
    el.innerHTML = `<span class="tab-name"></span><span class="tab-dirty">●</span><span class="tab-close" title="关闭标签">✕</span>`;
    el.querySelector('.tab-name').textContent = t.name;
    el.addEventListener('click', e => {
      if (e.target.classList.contains('tab-close')) { closeTab(t.id); return; }
      switchTab(t.id);
    });
    el.addEventListener('dblclick', () => renameTab(t.id));
    tabBar.appendChild(el);
  });
  const add = document.createElement('div');
  add.className = 'tab-add';
  add.textContent = '+';
  add.title = '新建标签 (Ctrl+T)';
  add.addEventListener('click', addTab);
  tabBar.appendChild(add);
}

function switchTab(id) {
  if (id === docs.active) return;
  commitEditorToTab();
  docs.active = id;
  const t = activeTab();
  editorText.value = t ? t.content : '';
  markDirty();
  doSave();          // 切标签即落盘，避免未保存内容滞留
  resetAutoLock();
  editorText.focus();
}

function addTab() {
  commitEditorToTab();
  const t = { id: newTabId(), name: '新标签', content: '' };
  docs.tabs.push(t);
  docs.active = t.id;
  editorText.value = '';
  markDirty();
  doSave();
  editorText.focus();
}

async function closeTab(id) {
  if (docs.tabs.length <= 1) { toast('至少保留一个标签', 'info'); return; }
  const t = docs.tabs.find(x => x.id === id);
  if (t && t.content.trim() && !(await tnConfirm(`删除标签「${t.name}」及其全部内容？此操作不可撤销。`, '删除'))) return;
  commitEditorToTab();
  const idx = docs.tabs.findIndex(x => x.id === id);
  docs.tabs.splice(idx, 1);
  if (docs.active === id) {
    docs.active = docs.tabs[Math.max(0, idx - 1)].id;
    editorText.value = activeTab().content;
  }
  markDirty();
  doSave();
}

async function renameTab(id) {
  const t = docs.tabs.find(x => x.id === id);
  if (!t) return;
  const name = await tnPrompt('标签名称：', t.name);
  if (name === null) return;
  const v = name.trim().slice(0, 20);
  if (v) { t.name = v; renderTabs(); doSave(); }
}

// ── 编辑器 ────────────────────────────────────────────
editorText.addEventListener('input', () => {
  markDirty();
  resetAutoLock();
});

editorText.addEventListener('keydown', resetAutoLock);
editorText.addEventListener('click', resetAutoLock);
let _lastMoveReset = 0;
document.addEventListener('mousemove', () => {
  const now = Date.now();
  if (now - _lastMoveReset > 2000 && state.screen === 'editor') { _lastMoveReset = now; resetAutoLock(); }
});

// 复制即清（R9）
editorText.addEventListener('copy', scheduleClipboardClear);
editorText.addEventListener('cut', scheduleClipboardClear);

function scheduleClipboardClear() {
  clearTimeout(state.clipboardTimer);
  toast('已复制，30 秒后自动清除剪贴板', 'info');
  state.clipboardTimer = setTimeout(async () => {
    // 优先走 Rust 侧 Win32 EmptyClipboard：
    // 窗口失焦时 WebView2 会拒绝 navigator.clipboard 写入（NotAllowedError）
    try {
      await invoke('clear_clipboard');
      toast('剪贴板已自动清除', 'success');
      return;
    } catch (e) { /* Rust 失败再退前端 API */ }
    try {
      await navigator.clipboard.writeText('');
      toast('剪贴板已自动清除', 'success');
    } catch (e2) {
      toast('剪贴板被占用，清除已跳过', 'warn');
    }
  }, 30000);
}

let _saveSeq = 0;
async function doSave() {
  if (!state.dirty) return true;
  saveStatus.className = 'saving';
  saveStatus.innerHTML = '<span>⟳</span> 保存中...';
  const seqAtStart = ++_saveSeq;

  try {
    commitEditorToTab();
    const payload = serializeDocs();
    const result = await invoke('save_content', { content: payload });
    // 在途期间用户又改了（seq 前进或序列化结果变化）→ 不清 dirty，交给下一次保存
    if (seqAtStart !== _saveSeq) { markDirty(); return true; }
    if (result && result.code === 'unchanged') {   // 错误码契约：结构化返回，文案/协议解耦
      state.dirty = false;
      state.savedText = payload;
      saveStatus.className = 'saved';
      saveStatus.innerHTML = '<span>✓</span> 已保存';
      updateTabDirty();
      return true;
    }
    state.savedText = payload;
    state.dirty = serializeDocs() !== payload;   // 比较式清脏（审查 P0-2）
    state.lastModified = new Date();
    saveStatus.className = state.dirty ? 'unsaved' : 'saved';
    saveStatus.innerHTML = state.dirty ? '<span>●</span> 未保存' : '<span>✓</span> 已保存';
    updateModifiedTime();
    updateTabDirty();
    return true;
  } catch (e) {
    saveStatus.className = 'error';
    saveStatus.innerHTML = '<span>✗</span> 保存失败';
    toast('保存失败: ' + (typeof e === 'string' ? e : '未知错误'), 'danger');
    return false;   // P1-2：调用方据此决定是否继续锁定
  }
}

function startUpdateWatch() {
  clearInterval(state.updateTimer);
  state.updateTimer = setInterval(checkUpdate, 300000); // 每 5 分钟复检
}

function startAutoSave() {
  clearInterval(state.saveTimer);
  state.saveTimer = setInterval(() => {
    if (state.dirty) doSave();
  }, 30000); // 每 30 秒自动保存
}

// 失焦保存
editorText.addEventListener('blur', () => { if (state.dirty) doSave(); });

// 关窗前兜底保存（Rust 侧 Destroyed 事件还有最后一道 flush）
window.addEventListener('beforeunload', () => {
  if (state.dirty) {
    commitEditorToTab(); invoke('save_content', { content: serializeDocs() }).catch(() => {});
  }
});

// 优雅关闭：后端拦截 CloseRequested → 通知前端 flush → 前端 destroy
(function registerGracefulClose() {
  try {
    const evt = window.__TAURI__ && window.__TAURI__.event;
    if (!evt) return;
    evt.listen('close-flush', async () => {
      try {
        if (state.dirty) await doSave();
      } catch (e) { /* 落盘失败交给 Rust 兜底 */ }
      // 窗口销毁统一由 Rust 侧 finish_close 执行
      try { await invoke('finish_close'); } catch (e) {}
    });
  } catch (e) { /* 非 Tauri 环境忽略 */ }
})();

function updateModifiedTime() {
  editorModified.textContent = `最后修改：${fmtTime(state.lastModified)}`;
}

function updateEditorUI() {
  editorText.value = activeTab() ? activeTab().content : '';
  charCount.textContent = `字符数：${editorText.value.length}`;
  updateModifiedTime();
  saveStatus.className = 'saved';
  saveStatus.innerHTML = '<span>✓</span> 已保存';
}

// ── 自动锁定（无操作 N 分钟，设置页可调/可关）──────────
function _lockSeconds() { return autoLockMinutes > 0 ? autoLockMinutes * 60 : 0; }

function startAutoLock() {
  clearInterval(state.autoLockTimer);
  if (_lockSeconds() === 0) { autoLockWarn.textContent = ''; return; } // 关闭档：不建计时器
  state.autoLockRemaining = _lockSeconds();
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
  if (_lockSeconds() === 0) return;
  state.autoLockRemaining = _lockSeconds();
  autoLockWarn.textContent = '';
}

async function doLock(auto = false) {
  // P2-10：单飞门闩，防自动锁定定时器与手动锁定并发重入
  if (state.locking) return;
  state.locking = true;
  try {
  // P1-2：保存失败则中止锁定（保留编辑器现场供重试），除非用户明确放弃
  if (state.dirty) {
    const ok = await doSave();
    if (!ok) {
      const giveUp = await tnDialog({
        message: '内容保存失败，锁定会丢失未保存的修改。\n建议：重试锁定（先排查磁盘/空间）或明确放弃本次修改。',
        okText: '放弃并锁定', cancelText: '留在编辑'
      });
      if (!giveUp) return;
    }
  }

  // P0-5：锁定即清剪贴板（原实现 clearTimeout 后明文永久残留，违反"复制即清"承诺）
  clearTimeout(state.clipboardTimer);
  try { await invoke('clear_clipboard'); } catch (e) { /* 尽力而为 */ }

  // 调用后端清除内存
  try { await invoke('lock_vault'); } catch (e) { /* ignore */ }

  // P2-8：前端 DOM 同步清明文（后端清零了，textarea/解密结果里还留着）
  editorText.value = '';
  const decRes = $('dec-result'); if (decRes) decRes.value = '';
  const encRes = $('enc-result'); if (encRes) encRes.value = '';
  lastDecrypted = '';

  docs = { __tnote: 1, active: '', tabs: [] };
  state.text = '';
  state.savedText = '';
  state.dirty = false;
  renderTabs();
  clearInterval(state.autoLockTimer);
  clearInterval(state.saveTimer);
  clearInterval(state.updateTimer);
  hideShareBubble();
  closeSearch();

  if (auto) toast('无操作超时，已自动锁定', 'warn');
  else toast('已锁定', 'info');

  showScreen('unlock');
  unlockPw.value = '';
  unlockPw.focus();
  } finally {
    state.locking = false;
  }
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
  if ((e.ctrlKey || e.metaKey) && e.key === 'h') {
    e.preventDefault();
    if (state.screen === 'editor' && !state.searchOpen) toggleSearch();
    if (state.searchOpen) $('replace-input').focus();
  }
  if ((e.ctrlKey || e.metaKey) && (e.key === '=' || e.key === '+')) {
    e.preventDefault();
    if (state.screen === 'editor') changeFont(2);
  }
  if ((e.ctrlKey || e.metaKey) && e.key === '-') {
    e.preventDefault();
    if (state.screen === 'editor') changeFont(-2);
  }
  if ((e.ctrlKey || e.metaKey) && e.key === '0') {
    e.preventDefault();
    if (state.screen === 'editor') { fontSize = FONT_DEF; applyFontSize(); toast('字号已重置', 'info', 1200); }
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 't') {
    e.preventDefault();
    if (state.screen === 'editor') addTab();
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 'e') {
    e.preventDefault();
    if (state.screen === 'editor') openEncryptModal();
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
  if (e.key === 'Escape') {
    // tn-dialog 置顶在场时由它自己处理（confirm 态焦点不在输入框，此前会穿透关掉背后模态）
    if ($('tn-dialog').style.display === 'flex') return;
    if (state.searchOpen) closeSearch();
    if (changepwModal.style.display === 'flex') hideChangePwModal();
    if ($('settings-modal').style.display === 'flex') $('settings-modal').style.display = 'none';
    if ($('share-modal').style.display === 'flex') $('share-modal').style.display = 'none';
    if ($('enc-modal').style.display === 'flex') $('enc-modal').style.display = 'none';
    if ($('dec-modal').style.display === 'flex') $('dec-modal').style.display = 'none';
    if (migrationModal.style.display === 'flex') hideMigrationModal();
    if (updateModal.style.display === 'flex') updateModal.style.display = 'none';
  }
});

function toggleSearch() {
  if (state.searchOpen) {
    closeSearch();
  } else {
    $('search-bar').classList.add('open');
    state.searchOpen = true;
    editorText.readOnly = true; // 搜索时锁定编辑器
    $('search-input').focus();
    // 如果编辑器里有选中内容，带入搜索框并直接定位
    const sel = editorText.value.substring(editorText.selectionStart, editorText.selectionEnd);
    if (sel && sel.length <= 80 && !sel.includes('\n')) {
      $('search-input').value = sel;
      runSearch();
    }
  }
}

function closeSearch() {
  $('search-bar').classList.remove('open');
  state.searchOpen = false;
  state.searchMatches = [];
  state.searchIdx = -1;
  $('search-count').textContent = '';
  $('search-input').value = '';
  $('replace-input').value = '';
  editorText.readOnly = false; // 恢复编辑
  editorText.focus();
}

// ── 替换 ──────────────────────────────────────────────
function markDirtyAndSave() {
  markDirty();
  if (state.dirty) doSave(); // 替换属于明确操作，立即落盘
}

function replaceOne() {
  if (!state.searchMatches.length) { runSearch(); if (!state.searchMatches.length) return; }
  const match = state.searchMatches[state.searchIdx];
  const repl = $('replace-input').value;
  const v = editorText.value;
  editorText.value = v.slice(0, match.start) + repl + v.slice(match.end);
  toast('已替换 1 处', 'success', 1500);
  markDirtyAndSave();
  runSearch(); // 重建匹配列表，自动跳到下一个
}

async function replaceAll() {
  if (!state.searchMatches.length) { runSearch(); if (!state.searchMatches.length) return; }
  const count = state.searchMatches.length;
  if (!(await tnConfirm(`确定替换全部 ${count} 处匹配吗？`, '替换全部'))) return;
  const query = $('search-input').value;
  const repl = $('replace-input').value;
  const caseSensitive = $('search-case').checked;
  const v = editorText.value;

  // 用已定位的 matches 从后往前替换，避免逐次 indexOf 的偏移问题
  let out = v;
  const sorted = state.searchMatches.slice().sort((a, b) => b.start - a.start);
  for (const m of sorted) {
    out = out.slice(0, m.start) + repl + out.slice(m.end);
  }
  editorText.value = out;
  toast(`已替换 ${count} 处`, 'success', 2000);
  markDirtyAndSave();
  runSearch();
}

$('btn-replace-one').addEventListener('click', replaceOne);
$('btn-replace-all').addEventListener('click', replaceAll);
$('replace-input').addEventListener('keydown', e => {
  if (e.key === 'Enter') {
    e.preventDefault();
    e.ctrlKey ? replaceAll() : replaceOne();
  }
  if (e.key === 'Escape') closeSearch();
});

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

  state.searchMatches = findMatches(text, query, caseSensitive);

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
  // 纵深防御：msg 可能含后端错误串，dot 用 DOM 拼装、文本走 textContent（审查 P3-XSS 面）
  const dot = document.createElement('span');
  dot.className = 'dot';
  el.appendChild(dot);
  el.appendChild(document.createTextNode(msg));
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
  checkPreimport();
  checkUpdate();
}

$('btn-restore').addEventListener('click', async () => {
  if (!(await tnConfirm('确定要从上次备份恢复吗？当前未保存的内容将被覆盖。', '恢复'))) return;
  try {
    const content = await invoke('restore_backup');
    docs = parseDocs(content);
    state.text = content;
    state.savedText = serializeDocs();
    state.dirty = false;
    editorText.value = activeTab() ? activeTab().content : '';
    renderTabs();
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

// ── 修改主密码 ────────────────────────────────────────
const changepwModal = $('changepw-modal');
const changepwOld = $('changepw-old');
const changepwNew = $('changepw-new');
const changepwConfirm = $('changepw-confirm');
const changepwMsg = $('changepw-msg');

function showChangePwModal() {
  changepwOld.value = '';
  changepwNew.value = '';
  changepwConfirm.value = '';
  setMsg(changepwMsg, '', '');
  changepwModal.style.display = 'flex';
  setTimeout(() => changepwOld.focus(), 50);
}
function hideChangePwModal() {
  changepwModal.style.display = 'none';
}

$('btn-changepw').addEventListener('click', showChangePwModal);
$('btn-changepw-cancel').addEventListener('click', hideChangePwModal);
changepwModal.addEventListener('click', e => {
  if (e.target === changepwModal) hideChangePwModal();
});
changepwConfirm.addEventListener('keydown', e => {
  if (e.key === 'Enter') $('btn-changepw-confirm').click();
});

$('btn-changepw-confirm').addEventListener('click', async () => {
  const oldPw = changepwOld.value, newPw = changepwNew.value, cfm = changepwConfirm.value;
  if (!oldPw) { setMsg(changepwMsg, '请输入当前主密码', 'error'); return; }
  if (newPw.length < 8) { setMsg(changepwMsg, `新密码至少 8 位（当前 ${newPw.length} 位）`, 'error'); return; }
  if (newPw !== cfm) { setMsg(changepwMsg, '两次输入的新密码不一致', 'error'); return; }
  if (newPw === oldPw) { setMsg(changepwMsg, '新密码与当前密码相同', 'error'); return; }

  const btn = $('btn-changepw-confirm');
  btn.disabled = true;
  btn.textContent = '重新加密中...';
  setMsg(changepwMsg, '正在用新密码重新加密（Argon2id 派生中）...', 'success');

  try {
    // 先把编辑器最新内容同步到后端，再改密（改密基于后端 content 重加密）
    if (state.dirty) await doSave();
    const relaxed2 = $('changepw-relaxed') ? $('changepw-relaxed').checked : false;
    await invoke('change_master_password', { oldPassword: oldPw, newPassword: newPw, relaxed: relaxed2 });
    if (relaxed2) toast('新密码为简单模式：离机爆破防护较弱，重要数据建议改用强密码', 'warn', 6000);
    changepwOld.value = ''; changepwNew.value = ''; changepwConfirm.value = '';
    hideChangePwModal();
    toast('主密码已修改', 'success');
  } catch (e) {
    setMsg(changepwMsg, typeof e === 'string' ? e : '修改失败', 'error');
  } finally {
    btn.disabled = false;
    btn.textContent = '确认修改';
  }
});

// ── 回退导入（仅存在导入前备份时显示）────────────────────
async function checkPreimport() {
  try {
    const exists = await invoke('has_preimport_backup');
    $('btn-preimport').style.display = exists ? '' : 'none';
  } catch (e) { /* ignore */ }
}

$('btn-preimport').addEventListener('click', async () => {
  if (!(await tnConfirm('确定回退到上次导入迁移包之前的密码库吗？\n当前库将被替换，回退后需重新解锁。', '回退'))) return;
  try {
    const msg = await invoke('restore_preimport_backup');
    // 后端已锁定 → 切回解锁页
    docs = { __tnote: 1, active: '', tabs: [] };
    state.text = '';
    state.savedText = '';
    state.dirty = false;
    renderTabs();
    clearInterval(state.autoLockTimer);
    clearInterval(state.saveTimer);
    showScreen('unlock');
    unlockPw.value = '';
    unlockPw.focus();
    setMsg(unlockMsg, msg, 'success');
    checkPreimport();
  } catch (e) {
    toast(typeof e === 'string' ? e : '回退失败', 'danger');
  }
});


// ── 更新检测：本地目录 + 可选远程源（URL 留空=不联网），启动后自动提示 ──
const updateModal = $('update-modal');
let updatePkgPath = null;      // 本地包
let updateRemote = null;       // 远程 {version,url,sha256,notes}
let updateSource = 'local';

let _updateCheckedThisSession = false;   // 每次打开应用只自动检测一次
async function checkUpdate({ force = false } = {}) {
  if (_updateCheckedThisSession && !force) return;
  _updateCheckedThisSession = true;
  try {
    const info = await invoke('check_local_update');
    if (info) { showUpdateModal('local', info.version, '', info.path); return; }
    const remote = await invoke('check_remote_update');
    if (remote) { updateRemote = remote; showUpdateModal('remote', remote.version, remote.notes, null); }
  } catch (e) { /* 无更新或检测失败：静默 */ }
}

function showUpdateModal(source, version, notes, pkgPath) {
  if (updateModal.style.display === 'flex') return;
  updateSource = source;
  if (source === 'local') { updatePkgPath = pkgPath; }
  $('update-version').textContent = 'v' + version;
  const notesEl = $('update-notes');
  if (notes) { notesEl.textContent = '更新内容：\n' + notes; notesEl.style.display = ''; }
  else notesEl.style.display = 'none';
  setMsg($('update-msg'), '', '');
  const btn = $('btn-update-now');
  btn.disabled = false; btn.textContent = '立即更新';
  updateModal.style.display = 'flex';
}

$('btn-check-update').addEventListener('click', async () => {
  try {
    const info = await invoke('check_local_update');
    if (info) {
      updatePkgPath = info.path;
      updateSource = 'local';
      $('update-version').textContent = 'v' + info.version;
      $('update-notes').style.display = 'none';
      setMsg($('update-msg'), '', '');
      const b = $('btn-update-now'); b.disabled = false; b.textContent = '立即更新';
      updateModal.style.display = 'flex';
      return;
    }
    const remote = await invoke('check_remote_update');
    if (remote) {
      updateRemote = remote;
      showUpdateModal('remote', remote.version, remote.notes, null);
      return;
    }
    toast('没有发现新版本', 'info');
  } catch (e) { toast('检测失败：' + (typeof e === 'string' ? e : e), 'warn'); }
});

// 更新地址读写
$('update-url-input').addEventListener('change', async () => {
  const u = $('update-url-input').value.trim();
  try {
    await invoke('set_settings', { patch: { updateUrl: u } });
    $('update-url-hint').textContent = u ? '已保存并启用' : '已清空（不联网检查）';
    toast('更新地址已保存', 'success', 1500);
  } catch (e) { toast(typeof e === 'string' ? e : '保存失败', 'danger'); }
});

$('btn-update-later').addEventListener('click', () => {
  updateModal.style.display = 'none';
});
updateModal.addEventListener('click', e => {
  if (e.target === updateModal) updateModal.style.display = 'none';
});

// 更新进度事件：downloading/verifying/installing
window.__TAURI__.event.listen('update-progress', ev => {
  const map = {
    downloading: '正在下载新版本（约 5 MB，请稍候）…',
    verifying: '下载完成，正在校验 sha256…',
    installing: '校验通过，正在启动静默安装，程序即将退出…'
  };
  const txt = map[ev.payload];
  if (!txt) return;
  setMsg($('update-msg'), txt, 'success');
  const btn = $('btn-update-now');
  if (ev.payload === 'downloading') btn.textContent = '下载中…';
  else if (ev.payload === 'verifying') btn.textContent = '校验中…';
  else btn.textContent = '启动安装…';
});

$('btn-update-now').addEventListener('click', async () => {
  const btn = $('btn-update-now');
  btn.disabled = true;

  if (updateSource === 'remote') {
    // 应用内下载 → sha256 校验 → 静默安装
    if (!updateRemote) { btn.disabled = false; setMsg($('update-msg'), '更新信息已失效，请关闭后重新检查更新', 'error'); return; }
    btn.textContent = '下载中…';
    setMsg($('update-msg'), '正在下载新版本（约 5 MB，视网络约 10~60 秒）…', 'success');
    try {
      const info = updateRemote;
      const msg = await invoke('download_and_install', { url: info.url, sha256: info.sha256 });
      setMsg($('update-msg'), msg, 'success');
      try { await doLock(false); } catch (e) {}
    } catch (e) {
      setMsg($('update-msg'), typeof e === 'string' ? e : '下载或安装失败', 'error');
      btn.disabled = false;
      btn.textContent = '立即更新';
    }
    return;
  }

  if (!updatePkgPath) { btn.disabled = false; return; }
  btn.textContent = '正在启动安装...';
  try {
    // 安装前重扫：弹窗打开期间目录内容可能已变（审查二轮），路径不一致即中止
    const fresh = await invoke('check_local_update');
    if (!fresh || fresh.path !== updatePkgPath) {
      throw '更新包已变化或被替换，已中止。请关闭弹窗重新检查更新。';
    }
    const msg = await invoke('install_local_update');
    setMsg($('update-msg'), msg, 'success');
    // 立即锁定内存中的明文，然后交给安装流程退出
    try { await doLock(false); } catch (e) {}
  } catch (e) {
    setMsg($('update-msg'), typeof e === 'string' ? e : '启动安装失败', 'error');
    btn.disabled = false;
    btn.textContent = '立即更新';
  }
});




// ── 二因子密钥文件开关 ─────────────────────────────────
let keyfileOn = false;
function renderKeyfileBtn() {
  const el = $('btn-keyfile');
  if (!el) return;
  el.textContent = keyfileOn ? '密钥文件·已启用' : '密钥文件·未启用';
  el.style.color = keyfileOn ? 'var(--success)' : 'var(--fg-muted)';
}
invoke('keyfile_status').then(r => { keyfileOn = !!(r && r.enabled); renderKeyfileBtn(); }).catch(() => {});

$('btn-keyfile').addEventListener('click', async () => {
  const btn = $('btn-keyfile');
  if (!keyfileOn) {
    const ok = await tnDialog({
      message: '启用后解锁需要"主密码 + 本机密钥文件"双因子：\n' +
               '· 数据库被拷到其他电脑/账户将无法破解\n' +
               '· 但丢失该密钥文件（如重装系统清掉 AppData）且未走迁移包 = 数据无法解锁\n\n' +
               '确认启用？',
      okText: '启用'
    });
    if (!ok) return;
    btn.textContent = '启用中...';
    try {
      const msg = await invoke('keyfile_enable');
      keyfileOn = true;
      renderKeyfileBtn();
      toast(msg, 'success', 6000);
    } catch (e) {
      renderKeyfileBtn();
      toast(typeof e === 'string' ? e : '启用失败', 'danger', 5000);
    }
  } else {
    const ok = await tnDialog({
      message: '停用后恢复单密码模式，本机密钥文件将被删除。确定？',
      okText: '停用'
    });
    if (!ok) return;
    btn.textContent = '停用中...';
    try {
      const msg = await invoke('keyfile_disable');
      keyfileOn = false;
      renderKeyfileBtn();
      toast(msg, 'success');
    } catch (e) {
      renderKeyfileBtn();
      toast(typeof e === 'string' ? e : '停用失败', 'danger');
    }
  }
});

// ── 截屏保护开关（调试可临时关闭，持久化，默认开）────────
let captureOn = true;
try { captureOn = localStorage.getItem('pwbook-capture') !== 'off'; } catch (e) {}

function renderCaptureBtn() {
  const el = $('btn-capture');
  if (!el) return;
  el.textContent = captureOn ? '截屏保护·开' : '截屏保护·关';
  el.style.color = captureOn ? 'var(--fg-muted)' : 'var(--warn)';
}

async function applyCapture(on) {
  try {
    await invoke('set_capture_protect', { enabled: on });
    captureOn = on;
    try { localStorage.setItem('pwbook-capture', on ? 'on' : 'off'); } catch (e) {}
    persistSettings({ captureProtect: on });
    renderCaptureBtn();
    toast(on ? '截屏保护已开启' : '截屏保护已关闭（窗口可被截图，调试完记得开回来）', on ? 'success' : 'warn', 2500);
  } catch (e) {
    toast('切换失败：' + (typeof e === 'string' ? e : e), 'danger');
  }
}

$('btn-capture').addEventListener('click', () => applyCapture(!captureOn));
// 启动时同步后端状态（若上次调试关了保护，本次继续关闭）
if (!captureOn) {
  // 等窗口就绪再调
  setTimeout(() => invoke('set_capture_protect', { enabled: false }).catch(() => {}), 300);
}
renderCaptureBtn();


// ── 设置弹窗 ──────────────────────────────────────────
function renderSettingsState() {
  let cur = 'dark';
  try { cur = localStorage.getItem('pwbook-theme') || 'dark'; } catch (e) {}
  document.querySelectorAll('.set-theme').forEach(b =>
    b.classList.toggle('active', b.dataset.themeId === cur));
  const lab = $('font-size-label');
  if (lab) lab.textContent = fontSize + 'px';
  renderCaptureBtn();
  const als = $('auto-lock-select');
  if (als) als.value = String(autoLockMinutes);
}

$('btn-settings').addEventListener('click', () => {
  renderSettingsState();
  $('settings-modal').style.display = 'flex';
});
$('btn-settings-close').addEventListener('click', () => { $('settings-modal').style.display = 'none'; });
$('auto-lock-select').addEventListener('change', () => {
  autoLockMinutes = parseInt($('auto-lock-select').value, 10) || 0;
  persistSettings({ autoLockMinutes: autoLockMinutes });
  if (state.screen === 'editor') startAutoLock(); // 立即生效（重开计时或停表）
  toast(autoLockMinutes === 0 ? '已关闭无操作自动锁定' : `无操作 ${autoLockMinutes} 分钟自动锁定`, 'info', 1800);
});
$('settings-modal').addEventListener('click', e => {
  if (e.target === $('settings-modal')) $('settings-modal').style.display = 'none';
});
document.querySelectorAll('.set-theme').forEach(b =>
  b.addEventListener('click', () => { applyTheme(b.dataset.themeId); renderSettingsState(); }));
const _btnFontReset = $('btn-font-reset');
if (_btnFontReset) _btnFontReset.addEventListener('click', () => {
  fontSize = FONT_DEF; applyFontSize(); toast('字号已重置', 'info', 1200);
});

// ── 选中浮动"以密文分享"气泡 ────────────────────────────
const shareBubble = $('share-bubble');
let bubbleTimer = null;

function hideShareBubble() {
  if (shareBubble) shareBubble.style.display = 'none';
}

function positionShareBubble() {
  if (!shareBubble) return;
  if (state.screen !== 'editor') { hideShareBubble(); return; }
  const end = editorText.selectionEnd;
  if (editorText.selectionStart === end) { hideShareBubble(); return; }

  // 镜像法：同排版隐藏 div 内测量选区末尾坐标
  const ta = editorText;
  const cs = getComputedStyle(ta);
  const mirror = document.createElement('div');
  mirror.style.cssText = 'position:absolute; visibility:hidden; top:0; left:-9999px;'
    + 'width:' + ta.clientWidth + 'px;'
    + 'font-family:' + cs.fontFamily + '; font-size:' + cs.fontSize + '; font-weight:' + cs.fontWeight + ';'
    + 'line-height:' + cs.lineHeight + '; padding:' + cs.padding + ';'
    + 'white-space:pre-wrap; word-wrap:break-word; overflow-wrap:break-word;';
  mirror.textContent = ta.value.slice(0, end);
  const marker = document.createElement('span');
  marker.textContent = 'X';
  mirror.appendChild(marker);
  ta.parentElement.appendChild(mirror);

  const wrapRect = ta.parentElement.getBoundingClientRect();
  const taRect = ta.getBoundingClientRect();
  let top = taRect.top - wrapRect.top + marker.offsetTop - ta.scrollTop - 40;
  let left = taRect.left - wrapRect.left + marker.offsetLeft - ta.scrollLeft;
  mirror.remove();

  if (top < 4) top = taRect.top - wrapRect.top + marker.offsetTop - ta.scrollTop + 24;
  const maxLeft = taRect.right - wrapRect.left - 160;
  if (left > maxLeft) left = maxLeft;
  if (left < 4) left = 4;

  shareBubble.style.top = top + 'px';
  shareBubble.style.left = left + 'px';
  shareBubble.style.display = 'block';
}

function scheduleBubble() {
  clearTimeout(bubbleTimer);
  bubbleTimer = setTimeout(positionShareBubble, 220);
}

editorText.addEventListener('mouseup', scheduleBubble);
editorText.addEventListener('keyup', e => {
  if (e.shiftKey || ['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End'].includes(e.key)) scheduleBubble();
  else hideShareBubble();
});
editorText.addEventListener('blur', () => setTimeout(hideShareBubble, 200));
editorText.addEventListener('input', hideShareBubble);
document.addEventListener('mousedown', e => {
  if (shareBubble && e.target !== shareBubble) hideShareBubble();
});
if (shareBubble) {
  shareBubble.addEventListener('mousedown', e => e.preventDefault()); // 保住选区
  shareBubble.addEventListener('click', () => {
    hideShareBubble();
    openEncryptModal();
  });
}

// ── 安全分享 ──────────────────────────────────────────
let shareState = { has_identity: false, pubkey: '', fingerprint: '', contacts: [] };
let lastDecrypted = '';

async function refreshShareState() {
  try {
    shareState = await invoke('share_status');
  } catch (e) { /* ignore */ }
}

function renderShareModal() {
  const idBox = $('share-identity-box');
  if (!shareState.has_identity) {
    idBox.innerHTML = `
      <div style="border:1px dashed var(--border); border-radius:8px; padding:14px; text-align:center;">
        <div style="font-size:12px; color:var(--fg-muted); margin-bottom:10px;">尚未创建分享身份。创建后你会获得一串公钥，发给朋友即可接收加密便签。</div>
        <button class="btn btn-primary" id="btn-share-init" style="width:100%;">创建分享身份</button>
      </div>`;
    $('btn-share-init').addEventListener('click', async () => {
      try {
        await invoke('share_init');
        await refreshShareState();
        renderShareModal();
        toast('分享身份已创建', 'success');
      } catch (e) { setMsg($('share-modal-msg'), typeof e === 'string' ? e : '创建失败', 'error'); }
    });
  } else {
    const short = shareState.pubkey.slice(0, 44) + '…' + shareState.pubkey.slice(-12);
    idBox.innerHTML = `
      <div style="border:1px solid var(--border); border-radius:8px; padding:12px;">
        <div style="font-size:12px; color:var(--fg-dim); margin-bottom:6px;">我的公钥（指纹 <b style="color:var(--primary);font-family:var(--mono);">${shareState.fingerprint}</b>）</div>
        <div style="font-size:10px; font-family:var(--mono); color:var(--fg-muted); word-break:break-all; margin-bottom:8px;">${short}</div>
        <div style="display:flex; gap:8px;">
          <button class="btn btn-ghost" id="btn-copy-pubkey" style="flex:1;">复制完整公钥</button>
          <button class="btn btn-danger-ghost" id="btn-reset-identity" style="flex:1;">重置身份</button>
        </div>
      </div>`;
    $('btn-copy-pubkey').addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(shareState.pubkey);
        toast('公钥已复制', 'success');
      } catch (e) {
        const ta = document.createElement('textarea');
        ta.value = shareState.pubkey;
        document.body.appendChild(ta);
        ta.select();
        document.execCommand('copy');
        ta.remove();
        toast('公钥已复制', 'success');
      }
    });
    $('btn-reset-identity').addEventListener('click', async () => {
      if (!(await tnConfirm('重置将作废旧私钥——朋友之前收到的密文将无法再解密，且需重新互发公钥。确定？', '重置'))) return;
      try {
        await invoke('share_reset');
        await refreshShareState();
        renderShareModal();
        toast('分享身份已重置', 'success');
      } catch (e) { setMsg($('share-modal-msg'), typeof e === 'string' ? e : '重置失败', 'error'); }
    });
  }

  const cBox = $('share-contacts-box');
  const list = shareState.contacts || [];
  if (!list.length) {
    cBox.innerHTML = '<div style="font-size:12px; color:var(--fg-muted);">联系人：暂无（在下方添加）</div>';
    return;
  }
  cBox.innerHTML = `<div style="font-size:12px; color:var(--fg-dim); margin-bottom:6px;">联系人（${list.length}）<span style="margin-left:8px; color:var(--fg-muted);">可继续粘贴其他朋友的公钥添加</span></div>` + list.map(c => `
    <div style="display:flex; align-items:center; gap:8px; border:1px solid var(--border); border-radius:8px; padding:8px 10px; margin-bottom:6px;">
      <span style="font-size:13px; flex:1;">${c.name.replace(/</g,'&lt;')}</span>
      <span style="font-size:10px; font-family:var(--mono); color:var(--fg-muted);">${c.fingerprint}</span>
      <span style="font-size:10px; color:${c.verified ? 'var(--success)' : 'var(--warn)'};">${c.verified ? '已核对' : '未核对'}</span>
      <span data-kid="${c.key_id}" class="del-contact" style="cursor:pointer; color:var(--fg-muted); padding:0 4px;">✕</span>
    </div>`).join('');
  cBox.querySelectorAll('.del-contact').forEach(el => el.addEventListener('click', async () => {
    try {
      await invoke('share_remove_contact', { keyId: el.dataset.kid });
      await refreshShareState();
      renderShareModal();
    } catch (e) { toast('删除失败', 'danger'); }
  }));
}

$('btn-share').addEventListener('click', async () => {
  await refreshShareState();
  renderShareModal();
  setMsg($('share-modal-msg'), '', '');
  $('share-modal').style.display = 'flex';
});
$('btn-share-close').addEventListener('click', () => { $('share-modal').style.display = 'none'; });
$('share-modal').addEventListener('click', e => { if (e.target === $('share-modal')) $('share-modal').style.display = 'none'; });

$('btn-share-add').addEventListener('click', async () => {
  const name = $('share-c-name').value.trim();
  const pk = $('share-c-pubkey').value.trim();
  if (!name) { setMsg($('share-modal-msg'), '请填写联系人名字', 'error'); return; }
  if (!pk.startsWith('TNPK1:')) { setMsg($('share-modal-msg'), '公钥应以 TNPK1: 开头（请复制完整）', 'error'); return; }
  try {
    const msg = await invoke('share_add_contact', { name, pubkey: pk, verified: $('share-c-verified').checked });
    $('share-c-name').value = '';
    $('share-c-pubkey').value = '';
    $('share-c-verified').checked = false;
    await refreshShareState();
    renderShareModal();
    setMsg($('share-modal-msg'), msg, 'success');
  } catch (e) { setMsg($('share-modal-msg'), typeof e === 'string' ? e : '添加失败', 'error'); }
});

// 加密弹窗
async function openEncryptModal() {
  await refreshShareState();
  if (!shareState.has_identity) {
    toast('请先在分享设置中创建身份', 'warn');
    $('btn-share').click();
    return;
  }
  const contacts = shareState.contacts || [];
  if (!contacts.length) {
    toast('请先添加联系人公钥', 'warn');
    $('btn-share').click();
    return;
  }
  const sel = $('enc-contact');
  sel.innerHTML = contacts.map(c => `<option value="${c.key_id}">${c.name.replace(/</g,'&lt;')}${c.verified ? '' : '（指纹未核对）'}</option>`).join('');
  const selLen = editorText.selectionEnd - editorText.selectionStart;
  $('enc-preview').textContent = selLen > 0
    ? `将加密选中的 ${selLen} 个字符`
    : '未选中内容——将加密整个正文（建议先选中要分享的行）';
  $('enc-stage1').style.display = '';
  $('enc-stage2').style.display = 'none';
  setMsg($('enc-modal-msg'), '', '');
  $('enc-modal').style.display = 'flex';
}

// 通用复制（clipboard API 失败时退 execCommand），成功后可选 30 秒清剪贴板
async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch (e) {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.cssText = 'position:fixed; opacity:0;';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch (e2) {}
    document.body.removeChild(ta);
    return ok;
  }
}

$('btn-enc-copy').addEventListener('click', async () => {
  const v = $('enc-result').value;
  if (!v) return;
  const ok = await copyText(v);
  toast(ok ? '密文已复制到剪贴板' : '复制失败，请手动全选复制', ok ? 'success' : 'error');
});

$('btn-enc-cancel').addEventListener('click', () => { $('enc-modal').style.display = 'none'; editorText.focus(); });
$('btn-enc-done').addEventListener('click', () => { $('enc-modal').style.display = 'none'; editorText.focus(); });
$('btn-enc-again').addEventListener('click', () => { $('enc-stage2').style.display = 'none'; $('enc-stage1').style.display = ''; });

$('btn-enc-go').addEventListener('click', async () => {
  const hasSel = editorText.selectionStart !== editorText.selectionEnd;
  const text = hasSel
    ? editorText.value.substring(editorText.selectionStart, editorText.selectionEnd)
    : editorText.value;
  const btn = $('btn-enc-go');
  btn.disabled = true;
  btn.textContent = '加密中...';
  try {
    const env = await invoke('share_encrypt', {
      recipientKeyId: $('enc-contact').value,
      text,
      note: $('enc-note').value.trim(),
      hybrid: $('enc-hybrid').checked,
    });
    $('enc-result').value = env;
    $('enc-stage1').style.display = 'none';
    $('enc-stage2').style.display = '';
    const copied = await copyText(env);
    toast(copied ? '密文已复制，可直接粘贴发送' : '请手动全选复制密文', copied ? 'success' : 'warn');
  } catch (e) {
    setMsg($('enc-modal-msg'), typeof e === 'string' ? e : '加密失败', 'error');
  } finally {
    btn.disabled = false;
    btn.textContent = '生成密文';
  }
});

// 解密弹窗
$('btn-unshare').addEventListener('click', async () => {
  await refreshShareState();
  if (!shareState.has_identity) {
    toast('请先在分享设置中创建身份', 'warn');
    $('btn-share').click();
    return;
  }
  const sel = editorText.selectionStart !== editorText.selectionEnd
    ? editorText.value.substring(editorText.selectionStart, editorText.selectionEnd)
    : '';
  $('dec-input').value = sel.startsWith('TNS') ? sel : '';
  $('dec-stage1').style.display = '';
  $('dec-stage2').style.display = 'none';
  setMsg($('dec-modal-msg'), '', '');
  $('dec-modal').style.display = 'flex';
  setTimeout(() => $('dec-input').focus(), 50);
});

$('btn-dec-cancel').addEventListener('click', () => { $('dec-modal').style.display = 'none'; });
$('btn-dec-close').addEventListener('click', () => { $('dec-modal').style.display = 'none'; lastDecrypted = ''; editorText.focus(); });

$('btn-dec-go').addEventListener('click', async () => {
  const env = $('dec-input').value.trim();
  if (!env) { setMsg($('dec-modal-msg'), '请粘贴密文', 'error'); return; }
  const btn = $('btn-dec-go');
  btn.disabled = true;
  btn.textContent = '解密中...';
  try {
    const r = await invoke('share_decrypt', { envelope: env });
    lastDecrypted = r.text;
    const fromHtml = r.sender ? `来自：<b>${r.sender.replace(/</g,'&lt;')}</b>　` : '';
    $('dec-meta').innerHTML = `${fromHtml}备注：<b>${(r.note || '无').replace(/</g, '&lt;')}</b>　模式：${r.mode}　${new Date().toLocaleString()}`;
    $('dec-result').value = r.text;
    $('dec-stage1').style.display = 'none';
    $('dec-stage2').style.display = '';
  } catch (e) {
    setMsg($('dec-modal-msg'), typeof e === 'string' ? e : '解密失败', 'error');
  } finally {
    btn.disabled = false;
    btn.textContent = '解密';
  }
});

$('btn-dec-copy').addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(lastDecrypted);
    toast('明文已复制，30 秒后自动清除剪贴板', 'info');
    scheduleClipboardClear();
  } catch (e) {
    toast('复制失败', 'warn');
  }
});

$('btn-dec-append').addEventListener('click', () => {
  if (!lastDecrypted) return;
  const d = new Date().toISOString().slice(0, 10);
  const block = `--- ${d} 收到密文解密\n${lastDecrypted}\n`;
  editorText.value = editorText.value + (editorText.value && !editorText.value.endsWith('\n') ? '\n' : '') + block;
  markDirty();
  doSave();
  $('dec-modal').style.display = 'none';
  lastDecrypted = '';
  toast('已保存到正文', 'success');
  editorText.focus();
});

// ── 启动 ──────────────────────────────────────────────
init();
invoke('app_ready').catch(() => {});
