#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod motion;
mod terminal;
mod theme;
mod updater;
mod views;

use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use keystone_ipc::{ApprovalBroker, start_ipc_server};
use keystone_mcp::McpServer;
use keystone_ssh::TunnelManager;
use keystone_vault::VaultStore;

use crate::app::{KeystoneApp, NavTab};
use crate::theme::{resolve_dark_mode, sync_gpui_theme};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--mcp") {
        let vault = match VaultStore::open_default() {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Keystone MCP failed to open vault: {e}");
                std::process::exit(1);
            }
        };
        if let Err(e) = McpServer::new(vault).run_stdio() {
            eprintln!("Keystone MCP error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let focus_approvals = args.iter().any(|a| a == "--focus-approvals");
    let just_updated = args.iter().any(|a| a == "--updated");
    run_gui(focus_approvals, just_updated);
}

fn run_gui(focus_approvals: bool, just_updated: bool) {
    // Eliminate Windows DWM DirectComposition alpha-bleed on frameless TitleBar
    unsafe {
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
    }

    let vault = VaultStore::open_default().expect("Failed to open Keystone vault");
    let settings = vault.get_settings().unwrap_or_default();
    let dark = resolve_dark_mode(settings.theme_mode);

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to start Tokio runtime"),
    );

    let (broker, ipc_rx) = ApprovalBroker::new();
    let ipc_port = rt
        .block_on(start_ipc_server(broker.clone()))
        .map(|d| d.port)
        .ok();
    let tunnels = TunnelManager::new();

    let initial_tab = if focus_approvals {
        NavTab::McpAudit
    } else {
        NavTab::Vaults
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            sync_gpui_theme(dark, None, cx);

            let default_size = if let Some(disp) = cx.primary_display() {
                let db = disp.bounds().size;
                let max_w = (f32::from(db.width) - 72.0).max(1024.0);
                let max_h = (f32::from(db.height) - 88.0).max(680.0);
                let w = (f32::from(db.width) * 0.84)
                    .clamp(1240.0, 1640.0)
                    .min(max_w);
                let h = (f32::from(db.height) * 0.84)
                    .clamp(760.0, 980.0)
                    .min(max_h);
                size(px(w.round()), px(h.round()))
            } else {
                size(px(1420.), px(880.))
            };

            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    default_size,
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(640.))),
                window_background: WindowBackgroundAppearance::Opaque,
                ..TitleBar::window_options()
            };

            let vault_c = vault.clone();
            let rt_c = rt.clone();
            let tunnels_c = tunnels.clone();
            let broker_c = broker.clone();
            let ipc_rx_holder = std::rc::Rc::new(std::cell::RefCell::new(Some(ipc_rx)));

            gpui_kit::open_window(opts, cx, move |window, cx| {
                window.set_window_title("Keystone");
                #[cfg(windows)]
                apply_windows_app_icon();
                sync_gpui_theme(dark, Some(window), cx);
                let rx = ipc_rx_holder.borrow_mut().take();
                cx.new(|cx| {
                    KeystoneApp::new(
                        vault_c,
                        rt_c,
                        tunnels_c,
                        broker_c,
                        ipc_port,
                        rx,
                        initial_tab,
                        just_updated,
                        window,
                        cx,
                    )
                })
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(windows)]
fn apply_windows_app_icon() {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetSystemMetrics, GetWindowThreadProcessId, ICON_BIG, ICON_SMALL,
        IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
    };
    use windows::core::{BOOL, PCWSTR};

    unsafe {
        let Ok(hmod) = GetModuleHandleW(None) else {
            return;
        };
        let big_sz = GetSystemMetrics(SM_CXICON).max(32);
        let small_sz = GetSystemMetrics(SM_CXSMICON).max(16);
        let big_icon = LoadImageW(
            Some(hmod.into()),
            PCWSTR(1usize as _),
            IMAGE_ICON,
            big_sz,
            big_sz,
            LR_SHARED,
        )
        .ok();
        let small_icon = LoadImageW(
            Some(hmod.into()),
            PCWSTR(1usize as _),
            IMAGE_ICON,
            small_sz,
            small_sz,
            LR_SHARED,
        )
        .ok();

        struct Ctx {
            pid: u32,
            big: isize,
            small: isize,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = unsafe { &*(lparam.0 as *const Ctx) };
            let mut win_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
                if win_pid == ctx.pid {
                    if ctx.big != 0 {
                        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(ctx.big)));
                    }
                    if ctx.small != 0 {
                        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(ctx.small)));
                    }
                }
            }
            BOOL(1)
        }

        let ctx = Ctx {
            pid: std::process::id(),
            big: big_icon.map(|h| h.0 as isize).unwrap_or(0),
            small: small_icon.map(|h| h.0 as isize).unwrap_or(0),
        };
        let _ = EnumWindows(Some(enum_proc), LPARAM((&ctx as *const Ctx) as isize));
    }
}
