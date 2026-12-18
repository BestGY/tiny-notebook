// 小小记录本 - Windows 桌面端入口
// 防止发布时弹出控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    password_note_lib::run();
}
