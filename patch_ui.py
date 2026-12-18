# -*- coding: utf-8 -*-
import io

# ============ index.html ============
p = 'frontend/index.html'
s = io.open(p, encoding='utf-8', newline='\n').read()

# 1) 标题栏瘦身：主题/A-/A+/密码 → 一个"设置"按钮
old = """          <button class="btn btn-ghost" id="btn-theme" title="切换主题风格">
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="5"/><path d="M12 1v2M12 21v2M4.22 4.22l1.42 1.42M18.36 18.36l1.42 1.42M1 12h2M21 12h2M4.22 19.78l1.42-1.42M18.36 5.64l1.42-1.42"/></svg>
          </button>
          <button class="btn btn-ghost" id="btn-font-down" title="缩小字号 (Ctrl+-)">A-</button>
          <button class="btn btn-ghost" id="btn-font-up" title="放大字号 (Ctrl+=)">A+</button>
          <button class="btn btn-ghost" id="btn-changepw" title="修改主密码">
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/></svg> 密码
          </button>
          <button class="btn btn-ghost" id="btn-search">"""
new = """          <button class="btn btn-ghost" id="btn-settings" title="设置（主题 / 字号 / 密码 / 数据）">
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg> 设置
          </button>
          <button class="btn btn-ghost" id="btn-search">"""
assert old in s, 'titlebar'
s = s.replace(old, new)

# 2) 状态栏瘦身：把 数据/恢复备份/回退导入/检查更新/截屏保护/导出迁移包 移入设置弹窗
old = """        <span class="status-right">
          <span id="auto-lock-warn"></span>
          <span class="status-hint" id="portable-badge" style="display:none; color: var(--primary);">便携模式</span>
          <span class="status-hint" id="btn-capture" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="防截屏保护：开启时窗口对截图/录屏工具不可见；调试需要截图时可临时关闭">截屏保护·开</span>
          <span class="status-hint" id="btn-check-update" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="检测安装目录/updates 目录中的新版本安装包">检查更新</span>
          <span class="status-hint" id="btn-preimport" style="display:none; color: var(--warn); cursor:pointer; text-decoration: underline dotted; opacity:.8;" title="撤销上次迁移包导入，回退到导入前的密码库">回退导入</span>
          <span class="status-hint" id="btn-restore" style="display:none; color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="从上次解锁时的备份恢复">恢复备份</span>
          <span class="status-hint" id="btn-export-migration" style="color: var(--fg-muted); cursor:pointer; text-decoration: underline dotted; opacity:.6;" title="打包导出到另一台电脑">导出迁移包</span>
          <span class="status-hint">AES-256-GCM</span>
        </span>"""
new = """        <span class="status-right">
          <span id="auto-lock-warn"></span>
          <span class="status-hint" id="portable-badge" style="display:none; color: var(--primary);">数据</span>
          <span class="status-hint">AES-256-GCM</span>
        </span>"""
assert old in s, 'statusbar'
s = s.replace(old, new)

# 3) 选中浮动气泡
old = """        <div id="privacy-overlay"><span>窗口已隐藏，点击继续</span></div>"""
new = """        <div id="privacy-overlay"><span>窗口已隐藏，点击继续</span></div>
        <div id="share-bubble" title="将选中内容加密成密文转发">&#128274; 以密文分享</div>"""
assert old in s, 'bubble'
s = s.replace(old, new)

# 4) 设置弹窗（放在 changepw-modal 之前）
settings_modal = r"""  <!-- Settings Modal -->
  <div id="settings-modal" style="display:none; position:fixed; inset:0; z-index:9999; background:rgba(0,0,0,.6); align-items:center; justify-content:center;">
    <div style="background:var(--bg-card); border:1px solid var(--border); border-radius:12px; padding:24px; width:420px; max-height:80vh; overflow-y:auto; box-shadow:0 16px 48px rgba(0,0,0,.4);">
      <h3 style="margin:0 0 16px; font-size:15px; font-weight:600; color:var(--fg);">设置</h3>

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
          <span id="font-size-label" style="font-size:12px; color:var(--fg-dim); min-width:44px; text-align:center;"></span>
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

      <div style="margin-top:18px; text-align:right;">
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

# 保存状态徽标防换行（问题1）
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

# 标题栏按钮不换行不压缩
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
.set-label { width: 44px; font-size: 12px; color: var(--fg-dim); flex-shrink: 0; }
.set-ctrl { display: flex; align-items: center; gap: 8px; flex-wrap: nowrap; }
.set-ctrl .btn { height: 28px; padding: 0 10px; font-size: 12px; }
.set-theme.active { color: var(--primary); border: 1px solid var(--primary); }
"""
s = s.rstrip() + '\n' + extra
io.open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('styles.css OK')
