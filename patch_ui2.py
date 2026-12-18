# -*- coding: utf-8 -*-
import io, re

# ============ index.html 剩余 ============
p = 'frontend/index.html'
s = io.open(p, encoding='utf-8', newline='\n').read()

# 1) 状态栏瘦身
old = """          <span class="status-hint" id="btn-preimport" style="display:none; color: var(--warn); cursor:pointer; text-decoration: underline dotted; opacity:.8;" title="撤销上次迁移包导入，回退到导入前的密码库">回退导入</span>
          <span class="status-hint" id="btn-restore" style="display:none; color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="从上次解锁时的备份恢复">恢复备份</span>
          <span class="status-hint" id="btn-capture" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="防截屏保护：开启时窗口对截图/录屏工具不可见；调试需要截图时可临时关闭">截屏保护·开</span>
          <span class="status-hint" id="btn-check-update" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="检测安装目录/updates 目录中的新版本安装包">检查更新</span>
          <span class="status-hint" id="btn-export-migration" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="打包导出到另一台电脑">导出迁移包</span>
"""
assert old in s, 'statusbar'
s = s.replace(old, "")

# 2) 选中浮动气泡
old = """        <div id="privacy-overlay"><span>窗口已隐藏，点击继续</span></div>"""
new = """        <div id="privacy-overlay"><span>窗口已隐藏，点击继续</span></div>
        <div id="share-bubble" title="将选中内容加密成密文转发">&#128274; 以密文分享</div>"""
assert old in s, 'bubble'
s = s.replace(old, new)

# 3) 设置弹窗
settings_modal = r"""  <!-- Settings Modal -->
  <div id="settings-modal" style="display:none; position:fixed; inset:0; z-index:9999; background:rgba(0,0,0,.6); align-items:center; justify-content:center;">
    <div style="background:var(--bg-card); border:1px solid var(--border); border-radius:12px; padding:24px; width:430px; max-height:80vh; overflow-y:auto; box-shadow:0 16px 48px rgba(0,0,0,.4);">
      <h3 style="margin:0 0 14px; font-size:15px; font-weight:600; color:var(--fg);">设置</h3>

      <div class="set-row"><span class="set-label">主题</span>
        <span class="set-ctrl" id="set-themes">
          <button class="btn btn-ghost set-theme" data-theme-id="dark">深色</button>
          <button class="btn btn-ghost set-theme" data-theme-id="light">浅色</button>
          <button class="btn btn-ghost set-theme" data-theme-id="warm">暖色</button>
          <button class="btn btn-ghost set-theme" data-theme-id="contrast">高对比</button>
        </span>
      </div>

      <div class="set-row"><span class="set-label">字号</span>
        <span class="set-ctrl">
          <button class="btn btn-ghost" id="btn-font-down">A-</button>
          <span id="font-size-label" style="font-size:12px; color:var(--fg-dim); min-width:40px; text-align:center;"></span>
          <button class="btn btn-ghost" id="btn-font-up">A+</button>
          <button class="btn btn-ghost" id="btn-font-reset">重置</button>
        </span>
      </div>

      <div class="set-row"><span class="set-label">安全</span>
        <span class="set-ctrl">
          <button class="btn btn-ghost" id="btn-changepw">修改主密码</button>
          <span class="status-hint" id="btn-capture" style="cursor:pointer; text-decoration: underline dotted; color:var(--fg-muted);" title="开启时窗口对截图/录屏工具不可见；调试需要截图时可临时关闭">截屏保护·开</span>
        </span>
      </div>

      <div class="set-row"><span class="set-label">更新</span>
        <span class="set-ctrl">
          <span class="status-hint" id="btn-check-update" style="cursor:pointer; text-decoration: underline dotted; color:var(--fg-muted);" title="检测安装目录/updates 目录中的新版本安装包">检查更新</span>
        </span>
      </div>

      <div class="set-row"><span class="set-label">数据</span>
        <span class="set-ctrl" style="flex-wrap:wrap;">
          <span class="status-hint" id="btn-restore" style="display:none; cursor:pointer; text-decoration: underline dotted; color:var(--fg-muted);" title="从上次解锁时的备份恢复">恢复备份</span>
          <span class="status-hint" id="btn-preimport" style="display:none; cursor:pointer; text-decoration: underline dotted; color:var(--warn);" title="撤销上次迁移包导入，回退到导入前的密码库">回退导入</span>
          <span class="status-hint" id="btn-export-migration" style="cursor:pointer; text-decoration: underline dotted; color:var(--fg-muted);" title="打包导出到另一台电脑">导出迁移包</span>
        </span>
      </div>

      <div style="margin-top:16px; text-align:right;">
        <button class="btn btn-ghost" id="btn-settings-close">关闭</button>
      </div>
    </div>
  </div>

"""
anchor = '  <!-- Change Master Password Modal -->'
assert anchor in s, 'settings anchor'
s = s.replace(anchor, settings_modal + anchor)

io.open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('index.html OK')

# ============ styles.css ============
p = 'frontend/styles.css'
s = io.open(p, encoding='utf-8', newline='\n').read()

old = """[data-component="save-status"] {
  font-size: 11px; font-weight: 500;
  display: flex; align-items: center; gap: 4px;
  padding: 4px 10px;
  border-radius: var(--radius-pill);
  transition: all var(--transition);
}"""
new = """[data-component="save-status"] {
  font-size: 11px; font-weight: 500;
  display: flex; align-items: center; gap: 4px;
  padding: 4px 10px;
  border-radius: var(--radius-pill);
  transition: all var(--transition);
  white-space: nowrap; flex-shrink: 0;
}"""
assert old in s, 'save-status css'
s = s.replace(old, new)

old = ".title-actions { display: flex; gap: 6px; align-items: center; }"
new = ".title-actions { display: flex; gap: 6px; align-items: center; flex-shrink: 0; }\n.title-actions .btn { white-space: nowrap; flex-shrink: 0; }"
assert old in s, 'title-actions css'
s = s.replace(old, new)

extra = r"""
/* 选中浮动分享气泡 */
#share-bubble {
  position: absolute; z-index: 120; display: none;
  padding: 6px 13px; border-radius: var(--radius-pill);
  background: var(--primary); color: #fff;
  font-size: 12px; font-weight: 500; cursor: pointer;
  box-shadow: var(--shadow); white-space: nowrap; user-select: none;
  animation: searchIn .15s ease both;
}
#share-bubble:hover { background: var(--primary-hover); }

/* 设置弹窗行 */
.set-row { display: flex; align-items: center; gap: 12px; padding: 9px 0; border-bottom: 1px solid var(--border); }
.set-row:last-of-type { border-bottom: none; }
.set-label { width: 40px; font-size: 12px; color: var(--fg-dim); flex-shrink: 0; }
.set-ctrl { display: flex; align-items: center; gap: 8px; flex-wrap: nowrap; }
.set-ctrl .btn { height: 28px; padding: 0 10px; font-size: 12px; }
.set-theme.active { color: var(--primary); border: 1px solid var(--primary); }
"""
s = s.rstrip() + '\n' + extra
io.open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('styles.css OK')

# ============ app.js ============
p = 'frontend/app.js'
s = io.open(p, encoding='utf-8', newline='\n').read()

old = "$('btn-theme').addEventListener('click', cycleTheme);"
assert old in s, 'a1'
s = s.replace(old, "")

old = """function applyFontSize() {
  editorText.style.fontSize = fontSize + 'px';
  editorText.style.lineHeight = '1.75';
  try { localStorage.setItem('pwbook-font', String(fontSize)); } catch (e) {}
}"""
new = """function applyFontSize() {
  editorText.style.fontSize = fontSize + 'px';
  editorText.style.lineHeight = '1.75';
  try { localStorage.setItem('pwbook-font', String(fontSize)); } catch (e) {}
  const lab = $('font-size-label');
  if (lab) lab.textContent = fontSize + 'px';
}"""
assert old in s, 'a2'
s = s.replace(old, new)

block = r"""
// ── 设置弹窗 ──────────────────────────────────────────
function renderSettingsState() {
  let cur = 'dark';
  try { cur = localStorage.getItem('pwbook-theme') || 'dark'; } catch (e) {}
  document.querySelectorAll('.set-theme').forEach(b =>
    b.classList.toggle('active', b.dataset.themeId === cur));
  const lab = $('font-size-label');
  if (lab) lab.textContent = fontSize + 'px';
  renderCaptureBtn();
}

$('btn-settings').addEventListener('click', () => {
  renderSettingsState();
  $('settings-modal').style.display = 'flex';
});
$('btn-settings-close').addEventListener('click', () => { $('settings-modal').style.display = 'none'; });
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
  const start = editorText.selectionStart;
  const end = editorText.selectionEnd;
  if (start === end) { hideShareBubble(); return; }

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
  shareBubble.addEventListener('mousedown', e => e.preventDefault()); // 保选区
  shareBubble.addEventListener('click', () => {
    hideShareBubble();
    openEncryptModal();
  });
}

"""
anchor = "// ── 安全分享 ──────────────────────────────────────────"
assert anchor in s, 'a4'
s = s.replace(anchor, block + anchor)

old = """    if ($('share-modal').style.display === 'flex') $('share-modal').style.display = 'none';"""
new = """    if ($('settings-modal').style.display === 'flex') $('settings-modal').style.display = 'none';
    if ($('share-modal').style.display === 'flex') $('share-modal').style.display = 'none';"""
assert old in s, 'a5'
s = s.replace(old, new)

old = """  clearInterval(state.updateTimer);
  clearTimeout(state.clipboardTimer);
  closeSearch();"""
new = """  clearInterval(state.updateTimer);
  clearTimeout(state.clipboardTimer);
  hideShareBubble();
  closeSearch();"""
assert old in s, 'a6'
s = s.replace(old, new)

io.open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('app.js OK')
