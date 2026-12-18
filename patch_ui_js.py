# -*- coding: utf-8 -*-
import io

p = 'frontend/app.js'
s = io.open(p, encoding='utf-8', newline='\n').read()

# 1) btn-theme 已从标题栏移除：去掉旧监听，主题改由设置弹窗选择
old = "$('btn-theme').addEventListener('click', cycleTheme);"
assert old in s, 'a1'
s = s.replace(old, "")

# 2) applyFontSize 同步设置弹窗里的字号标签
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

# 3) 设置弹窗逻辑 + 选中浮动气泡（插到"安全分享"区块前）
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
  if (start === end || document.activeElement !== editorText) { hideShareBubble(); return; }

  // 镜像法：把选区前的文本放进同排版隐藏 div，用其尺寸定位
  const ta = editorText;
  const mirror = document.createElement('div');
  const cs = getComputedStyle(ta);
  mirror.style.cssText = 'position:absolute; visibility:hidden; top:0; left:-9999px;'
    + 'width:' + ta.clientWidth + 'px;'
    + 'font:' + cs.font + '; font-size:' + cs.fontSize + '; line-height:' + cs.lineHeight + ';'
    + 'padding:' + cs.padding + '; white-space:pre-wrap; word-wrap:break-word; tab-size:' + (cs.tabSize || 4) + ';';
  mirror.textContent = ta.value.slice(0, end);
  const marker = document.createElement('span');
  marker.textContent = '\u200bX'; // 零宽+字符，取选区末尾位置
  mirror.appendChild(marker);
  document.body.appendChild(mirror);

  const taRect = ta.getBoundingClientRect();
  const wrapRect = ta.parentElement.getBoundingClientRect();
  let top = taRect.top - wrapRect.top + marker.offsetTop - ta.scrollTop - 40;
  let left = taRect.left - wrapRect.left + marker.offsetLeft - ta.scrollLeft;
  document.body.removeChild(mirror);

  if (top < 4) top = taRect.top - wrapRect.top + 8; // 选区在第一行时放下方
  const maxLeft = taRect.right - wrapRect.left - 150;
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
editorText.addEventListener('blur', () => setTimeout(hideShareBubble, 150));
editorText.addEventListener('input', hideShareBubble);
document.addEventListener('mousedown', e => {
  if (shareBubble && e.target !== shareBubble) hideShareBubble();
});
shareBubble.addEventListener('mousedown', e => e.preventDefault()); // 不让点击导致选区丢失
shareBubble.addEventListener('click', () => {
  hideShareBubble();
  openEncryptModal();
});
$('btn-lock') && 0;

"""
anchor = "// ── 安全分享 ──────────────────────────────────────────"
assert anchor in s, 'a4'
s = s.replace(anchor, block + anchor)

# 4) renderCaptureBtn 已有，确保定义顺序无碍：block 里调用 renderCaptureBtn 在运行时才发生，OK
# 5) Escape 关闭设置弹窗
old = """    if ($('share-modal').style.display === 'flex') $('share-modal').style.display = 'none';"""
new = """    if ($('settings-modal').style.display === 'flex') $('settings-modal').style.display = 'none';
    if ($('share-modal').style.display === 'flex') $('share-modal').style.display = 'none';"""
assert old in s, 'a5'
s = s.replace(old, new)

# 6) doLock 时隐藏气泡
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
