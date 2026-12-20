//! The application icon shown in window decorations, the taskbar and the Dock.

use winit::window::{Icon, WindowAttributes};

static WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/rabbithole-128.png");
#[cfg(target_os = "macos")]
static DOCK_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/rabbithole-256.png");

fn window_icon() -> Option<Icon> {
    let decoded = image::load_from_memory_with_format(WINDOW_ICON_PNG, image::ImageFormat::Png)
        .map_err(|e| e.to_string())
        .map(|i| i.to_rgba8());
    match decoded.and_then(|rgba| {
        let (w, h) = rgba.dimensions();
        Icon::from_rgba(rgba.into_raw(), w, h).map_err(|e| e.to_string())
    }) {
        Ok(icon) => Some(icon),
        Err(e) => {
            eprintln!("rabbithole: could not load the window icon: {e}");
            None
        }
    }
}

/// Windows: an icon from the executable's icon group (resource 1, embedded
/// by `app/build.rs`), at the size the shell asks for.
#[cfg(windows)]
fn resource_icon(px: u32) -> Option<Icon> {
    use winit::dpi::PhysicalSize;
    use winit::platform::windows::IconExtWindows;
    match Icon::from_resource(1, Some(PhysicalSize::new(px, px))) {
        Ok(icon) => Some(icon),
        Err(e) => {
            eprintln!("rabbithole: could not load the {px}px icon from the executable: {e}");
            None
        }
    }
}

/// Adds the window (and, on Windows, the taskbar) icon to the attributes.
/// Windows takes both from the executable's icon group (16 px for the
/// caption, 32 px for the taskbar) and falls back to the PNG; other
/// platforms use the 128 px PNG.
pub fn with_icon(attrs: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        let small = resource_icon(16);
        let large = resource_icon(32);
        if small.is_some() || large.is_some() {
            let fallback = if small.is_none() || large.is_none() { window_icon() } else { None };
            return attrs
                .with_taskbar_icon(large.or_else(|| fallback.clone()))
                .with_window_icon(small.or(fallback));
        }
        let Some(icon) = window_icon() else { return attrs };
        return attrs.with_taskbar_icon(Some(icon.clone())).with_window_icon(Some(icon));
    }
    #[cfg(not(windows))]
    {
        let Some(icon) = window_icon() else { return attrs };
        attrs.with_window_icon(Some(icon))
    }
}

/// Sets the macOS Dock icon, which winit has no API for.
#[cfg(target_os = "macos")]
pub fn set_dock_icon() {
    use objc2::rc::Retained;
    use objc2::ClassType;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{MainThreadMarker, NSData};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let data = NSData::with_bytes(DOCK_ICON_PNG);
    let image: Option<Retained<NSImage>> = NSImage::initWithData(NSImage::alloc(), &data);
    match image {
        Some(image) => unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) },
        None => eprintln!("rabbithole: could not load the Dock icon"),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_dock_icon() {}
