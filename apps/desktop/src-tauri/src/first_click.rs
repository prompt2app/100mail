//! macOS：窗口在后台时，第一次点击通常只用来激活应用，按钮收不到这一次点击（要点两次）。
//!
//! `acceptFirstMouse` 只解决「把点击送进 webview」，窗口通过某些方式重新显示时仍会退化成
//! 「第一下只激活」（tauri#6781）。这里在事件派发前用本地事件监听器先激活应用，
//! 再原样放行事件：窗口已经是激活状态，这一次点击就会被当成正常点击处理。
//!
//! P2A_CLICK_DEBUG=1 时还会记录每次按下时焦点里有没有输入法未上屏的文字（排查输入法相关的点击问题）。

#[cfg(target_os = "macos")]
pub fn install() {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventMask};

    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            log_marked_text(&app);
            if !app.isActive() {
                tracing::info!("首次点击：窗口在后台，先激活应用，这次点击照常生效");
                // macOS 14 起标记为废弃（改用 activate），但老系统上没有 activate，继续用它。
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
            }
        }
        event.as_ptr()
    });
    // 监听器注册后一直有效；返回的 token 只在移除时用，应用生命周期内不需要移除此监听器。
    unsafe {
        let _ = NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseDown, &block);
    }
    tracing::info!("已安装首次点击激活监听（窗口在后台时第一下点击也生效）");
}

/// 调试：记录按下时焦点里有没有输入法未上屏的文字（只在 P2A_CLICK_DEBUG=1 时）。
#[cfg(target_os = "macos")]
fn log_marked_text(app: &objc2_app_kit::NSApplication) {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, sel};

    if std::env::var_os("P2A_CLICK_DEBUG").is_none() {
        return;
    }
    let Some(window) = app.keyWindow() else { return };
    let Some(responder) = window.firstResponder() else { return };
    let responder: &AnyObject = &responder;
    // SAFETY: respondsToSelector: / hasMarkedText 都是无参、返回 BOOL 的 Objective-C 方法
    let can: Bool = unsafe { msg_send![responder, respondsToSelector: sel!(hasMarkedText)] };
    let marked = can.as_bool() && {
        let m: Bool = unsafe { msg_send![responder, hasMarkedText] };
        m.as_bool()
    };
    tracing::warn!("click:native 按下：未上屏文字 {marked}");
}

#[cfg(not(target_os = "macos"))]
pub fn install() {}
