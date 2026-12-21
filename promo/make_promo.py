# -*- coding: utf-8 -*-
"""生成公众号推广配图：封面 + 5 张卖点图 + 结尾图（产品视觉：深棕黑 + 琥珀 #f59e0b）"""
import sys
sys.path.insert(0, 'E:/AIWork/tmp_tests/pylibs')
from PIL import Image, ImageDraw, ImageFont
import os, math

OUT = 'E:/AIWork/QoderWorkFile/diary/diary-rs/promo'
os.makedirs(OUT, exist_ok=True)

AMBER = (245, 158, 11)
AMBER_SOFT = (253, 230, 138)
DARK = (23, 23, 28)
DARK2 = (31, 26, 18)
INK = (35, 31, 26)
GRAY = (120, 115, 108)
LIGHT_BG = (250, 249, 246)
CARD_BG = (255, 255, 255)
GREEN = (34, 160, 90)

def F(size, bold=False):
    return ImageFont.truetype('C:/Windows/Fonts/msyhbd.ttc' if bold else 'C:/Windows/Fonts/msyh.ttc', size)

def rrect(d, xy, r, fill=None, outline=None, width=1):
    d.rounded_rectangle(xy, radius=r, fill=fill, outline=outline, width=width)

def vgrad(w, h, c1, c2):
    img = Image.new('RGB', (w, h))
    px = img.load()
    for y in range(h):
        t = y / max(h - 1, 1)
        r = int(c1[0] + (c2[0] - c1[0]) * t)
        g = int(c1[1] + (c2[1] - c1[1]) * t)
        b = int(c1[2] + (c2[2] - c1[2]) * t)
        for x in range(w):
            px[x, y] = (r, g, b)
    return img

def draw_notebook_icon(d, cx, cy, s, stroke, lw=None):
    """日记本+锁扣 图标（A 方案），中心 (cx,cy)，尺寸 s"""
    lw = lw or max(3, int(s * 0.055))
    x0, y0 = cx - s * 0.36, cy - s * 0.42
    w, h = s * 0.72, s * 0.84
    r = s * 0.07
    rrect(d, [x0, y0, x0 + w, y0 + h], r, outline=stroke, width=lw)
    # 装订线
    for i in (0.25, 0.5, 0.75):
        yy = y0 + h * i
        d.line([x0, yy, x0 + s * 0.14, yy], fill=stroke, width=lw)
        d.line([x0, yy, x0, yy], fill=stroke)
    # 锁扣（琥珀）：锁梁弧 + 锁牌
    pcx, pcy = cx + s * 0.10, cy + s * 0.02
    pw, ph = s * 0.26, s * 0.20
    pr = s * 0.04
    shackle_r = s * 0.09
    d.arc([pcx - shackle_r, pcy - ph / 2 - shackle_r * 1.4, pcx + shackle_r, pcy - ph / 2 + shackle_r * 0.6],
          180, 360, fill=AMBER, width=max(2, lw - 1))
    d.line([pcx - shackle_r, pcy - ph / 2, pcx - shackle_r, pcy - ph / 2 + s * 0.05], fill=AMBER, width=max(2, lw - 1))
    d.line([pcx + shackle_r, pcy - ph / 2, pcx + shackle_r, pcy - ph / 2 + s * 0.05], fill=AMBER, width=max(2, lw - 1))
    rrect(d, [pcx - pw / 2, pcy - ph / 2 + s * 0.03, pcx + pw / 2, pcy + ph / 2 + s * 0.03], pr,
          outline=AMBER, width=max(2, lw - 1))
    d.ellipse([pcx - s * 0.02, pcy + s * 0.02, pcx + s * 0.02, pcy + s * 0.06], fill=AMBER)

def chip(d, x, y, text, fg=AMBER, bg=None, size=22, pad=14):
    f = F(size)
    tw = d.textlength(text, font=f)
    h = size + pad
    rrect(d, [x, y, x + tw + pad * 2, y + h], h // 2, fill=bg, outline=fg, width=2)
    d.text((x + pad, y + pad // 2 - 2), text, font=f, fill=fg)
    return x + tw + pad * 2

def text_block(d, xy, lines, font, fill, gap=10):
    x, y = xy
    f = font
    for ln in lines:
        d.text((x, y), ln, font=f, fill=fill)
        y += f.size + gap
    return y

# ============ 1. 封面 900x383 ============
img = vgrad(900, 383, DARK, DARK2)
d = ImageDraw.Draw(img)
# 右侧大图标
draw_notebook_icon(d, 745, 190, 210, (150, 142, 130), lw=7)
# 光晕点缀
d.ellipse([700, 150, 790, 240], outline=(60, 52, 38), width=2)
# 标题
d.text((56, 74), '小小记录本', font=F(58, True), fill=(245, 243, 240))
d.text((58, 156), '私密笔记，只锁在自己的电脑里', font=F(26), fill=AMBER)
# 底部标签
x = 58
for t in ('银行级加密', '完全离线', '免费无广告'):
    x = chip(d, x, 252, t, fg=AMBER, size=20, pad=12) + 12
d.text((58, 322), 'Windows 桌面小工具 · 5MB · 双击即用', font=F(16), fill=(120, 115, 108))
img.save(f'{OUT}/01_cover.png')

# ============ 通用浅色卖点卡 900x520 ============
def card(idx, tag, title, sub, bullets, icon_fn):
    img = Image.new('RGB', (900, 520), LIGHT_BG)
    d = ImageDraw.Draw(img)
    # 顶部色条
    d.rectangle([0, 0, 900, 8], fill=AMBER)
    # 编号+标题
    d.text((56, 48), tag, font=F(20, True), fill=AMBER)
    d.text((56, 84), title, font=F(40, True), fill=INK)
    d.text((56, 146), sub, font=F(22), fill=GRAY)
    # 左侧要点
    y = 205
    for b in bullets:
        d.ellipse([60, y + 10, 70, y + 20], fill=AMBER)
        d.text((86, y), b, font=F(22), fill=INK)
        y += 46
    # 右侧图形区
    icon_fn(d, 660, 300)
    img.save(f'{OUT}/{idx}_{tag[:2]}.png'.replace('0', '0'))
    return img

# --- 02 本地加密 ---
def ic_lock(d, cx, cy):
    rrect(d, [cx - 110, cy - 130, cx + 110, cy + 130], 24, fill=CARD_BG, outline=(230, 226, 218), width=3)
    # 盾牌
    pts = [(cx, cy - 84), (cx + 62, cy - 60), (cx + 62, cy + 8), (cx, cy + 78), (cx - 62, cy + 8), (cx - 62, cy - 60)]
    d.polygon(pts, outline=AMBER, width=6)
    d.line([cx - 26, cy - 6, cx - 6, cy + 22, cx + 32, cy - 26], fill=GREEN, width=9, joint='curve')
    d.text((cx - 96, cy + 92), 'AES-256-GCM', font=F(18, True), fill=GRAY)
card('02', '卖点 01', '数据只在你电脑里', '密码本是一个加密文件，存在你自己的硬盘上',
     ['没有账号、没有注册、没有服务器', 'AES-256-GCM 银行同款加密算法', '猜密码每次要算 2 秒，暴力破解没门'], ic_lock)

# --- 03 忘记也不怕（备份/迁移）---
def ic_backup(d, cx, cy):
    rrect(d, [cx - 110, cy - 130, cx + 110, cy + 130], 24, fill=CARD_BG, outline=(230, 226, 218), width=3)
    # 电脑 -> 电脑 迁移箭头
    for dx in (-58, 58):
        rrect(d, [cx + dx - 40, cy - 46, cx + dx + 40, cy + 18], 6, outline=INK, width=5)
        d.line([cx + dx - 18, cy + 30, cx + dx + 18, cy + 30], fill=INK, width=5)
    d.line([cx - 14, cy - 14, cx + 12, cy - 14], fill=AMBER, width=6)
    d.polygon([(cx + 12, cy - 24), (cx + 30, cy - 14), (cx + 12, cy - 4)], fill=AMBER)
    d.text((cx - 84, cy + 62), '迁移包 · 双层加密', font=F(18, True), fill=GRAY)
card('03', '卖点 02', '换电脑，一键搬走', '导出迁移包，新电脑导入，密码和笔记完整延续',
     ['迁移包本身再次加密，网盘中转也不怕', '每次解锁自动留备份，误删可回退', 'U 盘模式：整个程序+数据插在 U 盘带走'], ic_backup)

# --- 04 密文分享 ---
def ic_share(d, cx, cy):
    rrect(d, [cx - 110, cy - 130, cx + 110, cy + 130], 24, fill=CARD_BG, outline=(230, 226, 218), width=3)
    # 信封 + 火漆
    rrect(d, [cx - 70, cy - 44, cx + 70, cy + 44], 8, outline=INK, width=5)
    d.line([cx - 70, cy - 40, cx, cy + 6, cx + 70, cy - 40], fill=INK, width=5)
    d.ellipse([cx - 16, cy + 2, cx + 16, cy + 34], fill=AMBER)
    d.text((cx - 78, cy + 62), '微信发出去也解不开', font=F(18, True), fill=GRAY)
card('04', '卖点 03', '把秘密发给朋友', '选中文字一键加密成密文，对方用你的密码才能解开',
     ['密码走电话/当面说，密文走微信——两把钥匙不同路', '可选抗量子模式，抵御未来算力破解', '指纹校验：确认收到的是你本人发的'], ic_share)

# --- 05 防窥 ---
def ic_privacy(d, cx, cy):
    rrect(d, [cx - 110, cy - 130, cx + 110, cy + 130], 24, fill=CARD_BG, outline=(230, 226, 218), width=3)
    # 眼睛 + 斜线
    d.ellipse([cx - 66, cy - 40, cx + 66, cy + 40], outline=INK, width=5)
    d.ellipse([cx - 22, cy - 22, cx + 22, cy + 22], fill=INK)
    d.line([cx - 74, cy + 52, cx + 74, cy - 52], fill=AMBER, width=9)
    d.text((cx - 90, cy + 62), '截屏软件拍到的是黑图', font=F(18, True), fill=GRAY)
card('05', '卖点 04', '办公室摸鱼级防窥', '窗口对截屏/录屏工具隐身，复制过的内容自动清理',
     ['防截屏保护：录屏软件里你的笔记是黑的', '剪贴板 30 秒自动清除，不留痕迹', '离开一会儿自动锁屏，回来要输密码'], ic_privacy)

# --- 06 一键更新 ---
def ic_update(d, cx, cy):
    rrect(d, [cx - 110, cy - 130, cx + 110, cy + 130], 24, fill=CARD_BG, outline=(230, 226, 218), width=3)
    # 环形箭头
    d.arc([cx - 56, cy - 56, cx + 56, cy + 56], 300, 180, fill=INK, width=6)
    d.polygon([(cx + 44, cy - 52), (cx + 66, cy - 30), (cx + 30, cy - 26)], fill=INK)
    d.line([cx, cy - 26, cx, cy + 22], fill=AMBER, width=7)
    d.polygon([(cx - 14, cy + 8), (cx + 14, cy + 8), (cx, cy + 30)], fill=AMBER)
    d.text((cx - 80, cy + 62), '打开应用自动提示升级', font=F(18, True), fill=GRAY)
card('06', '卖点 05', '升级只要点一下', '发现新版本弹窗提示，点"立即更新"自动下载安装',
     ['下载后先验 SHA-256 指纹，防篡改', '全程静默无窗口，装完重开即新版', '不放心联网？也可关闭自动检查'], ic_update)

# ============ 7. 结尾图 900x300 ============
img = vgrad(900, 300, DARK, DARK2)
d = ImageDraw.Draw(img)
d.text((56, 52), '你想要什么功能？', font=F(40, True), fill=(245, 243, 240))
d.text((56, 122), '这是个"听劝"的小工具——留言告诉我，下个版本可能就安排上了', font=F(22), fill=AMBER)
x = 56
for t in ('手机同步？', '导入备忘录？', 'Markdown？', '任意需求'):
    x = chip(d, x, 186, t, fg=(150, 142, 130), size=20, pad=12) + 12
img.save(f'{OUT}/07_ending.png')

print('generated:', sorted(os.listdir(OUT)))
