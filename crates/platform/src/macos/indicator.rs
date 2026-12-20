use super::list_windows;
use crate::Ripple;
use objc2::{AnyThread, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSImage, NSImageView,
    NSPanel, NSScreen, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

const SIDE: i32 = 52;
const SIZE: NSSize = NSSize::new(SIDE as f64, SIDE as f64);

pub(crate) struct Indicator {
    panel: Retained<NSPanel>,
    view: Retained<NSImageView>,
}

impl Indicator {
    pub(crate) fn new() -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let frame = NSRect::new(NSPoint::default(), SIZE);
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setLevel(objc2_app_kit::NSNormalWindowLevel);
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setExcludedFromWindowsMenu(true);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), frame);
        panel.setContentView(Some(&view));
        Some(Self { panel, view })
    }

    pub(crate) fn hide(&self) {
        self.panel.orderOut(None);
    }

    pub(crate) fn draw(&self, ripple: Ripple, progress: f32) -> bool {
        let Ok(windows) = list_windows() else {
            return false;
        };
        let own = self.panel.windowNumber() as u32;
        // Higher layers (including transparent full-screen system surfaces)
        // are already composited above this normal-level panel.
        let visible = windows.iter().find(|w| {
            w.id == ripple.id
                || (w.layer == 0
                    && w.id != own
                    && w.geometry.is_some_and(|g| ripple.overlaps(g, SIDE)))
        });
        if !visible.is_some_and(|w| {
            w.id == ripple.id && w.pid == ripple.pid && w.geometry == Some(ripple.geometry)
        }) {
            return false;
        }
        // AppKit uses bottom-left coordinates relative to the primary screen.
        let Some(primary) = NSScreen::screens(self.panel.mtm()).firstObject() else {
            return false;
        };
        let origin = NSPoint::new(
            f64::from(ripple.x) - SIZE.width / 2.,
            primary.frame().size.height - f64::from(ripple.y) - SIZE.height / 2.,
        );
        let Some(image) = image(ripple, progress) else {
            return false;
        };
        self.view.setImage(Some(&image));
        if self.panel.frame().origin != origin {
            self.panel.setFrameOrigin(origin);
        }
        if !self.panel.isVisible() {
            self.panel.orderFrontRegardless();
        }
        true
    }
}

fn image(ripple: Ripple, progress: f32) -> Option<Retained<NSImage>> {
    // Render at 2x for Retina. AppKit owns the tightly packed RGBA buffer.
    const PX: isize = SIDE as isize * 2;
    // SAFETY: Null planes request allocation by AppKit. The row stride and
    // dimensions below describe exactly PX * PX four-byte pixels.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), PX, PX, 8, 4, true, false,
            NSDeviceRGBColorSpace, PX * 4, 32,
        )?
    };
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: The newly allocated bitmap is exclusively owned until added to the image.
    let pixels = unsafe { std::slice::from_raw_parts_mut(data, (PX * PX * 4) as usize) };
    ripple.paint(pixels, PX as usize, 2., progress);
    let image = NSImage::initWithSize(NSImage::alloc(), SIZE);
    image.addRepresentation(&rep);
    Some(image)
}
