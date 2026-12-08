use tauri::{
    AppHandle, Wry,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{TrayIcon, TrayIconBuilder},
};

use crate::{
    model::TrayIconStyle as Icon,
    overlay::{Action, queue_action},
};

impl Icon {
    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Tanuki => include_bytes!("../assets/tray/tanuki.png"),
            Self::Cat => include_bytes!("../assets/tray/cat.png"),
            Self::Moon => include_bytes!("../assets/tray/moon.png"),
            Self::Terminal => include_bytes!("../assets/tray/terminal.png"),
            Self::Fox => include_bytes!("../assets/tray/fox.png"),
            Self::Leaf => include_bytes!("../assets/tray/leaf.png"),
            Self::Star => include_bytes!("../assets/tray/star.png"),
            Self::Frog => include_bytes!("../assets/tray/frog.png"),
            Self::Cloud => include_bytes!("../assets/tray/cloud.png"),
            Self::Mushroom => include_bytes!("../assets/tray/mushroom.png"),
            Self::Coffee => include_bytes!("../assets/tray/coffee.png"),
            Self::Candle => include_bytes!("../assets/tray/candle.png"),
            Self::Planet => include_bytes!("../assets/tray/planet.png"),
            Self::Flower => include_bytes!("../assets/tray/flower.png"),
            Self::Paw => include_bytes!("../assets/tray/paw.png"),
            Self::Ghost => include_bytes!("../assets/tray/ghost.png"),
            Self::Heart => include_bytes!("../assets/tray/heart.png"),
            Self::Acorn => include_bytes!("../assets/tray/acorn.png"),
        }
    }
    fn image(self) -> tauri::Result<Image<'static>> {
        let decoder = png::Decoder::new(self.bytes());
        let mut reader = decoder.read_info().map_err(std::io::Error::other)?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut pixels)
            .map_err(std::io::Error::other)?;
        Ok(Image::new_owned(pixels, info.width, info.height))
    }
}

pub struct Tray {
    handle: TrayIcon<Wry>,
    toggle: MenuItem<Wry>,
    icon: Icon,
    hidden: bool,
}

impl Tray {
    pub fn new(app: &AppHandle) -> tauri::Result<Self> {
        let settings = MenuItem::with_id(app, "tray-settings", "Settings", true, None::<&str>)?;
        let toggle = MenuItem::with_id(app, "tray-toggle", "Hide pet", true, None::<&str>)?;
        let separator = PredefinedMenuItem::separator(app)?;
        let quit = MenuItem::with_id(app, "tray-quit", "Quit Tanuki", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&settings, &toggle, &separator, &quit])?;
        let handle = TrayIconBuilder::with_id("tanuki")
            .icon(Icon::Tanuki.image()?)
            .tooltip("Tanuki")
            .menu(&menu)
            .on_menu_event(|_, event| {
                let action = match event.id().as_ref() {
                    "tray-settings" => Action::Settings,
                    "tray-toggle" => Action::TogglePet,
                    "tray-quit" => Action::Quit,
                    _ => return,
                };
                queue_action(action);
            })
            .build(app)?;
        Ok(Self {
            handle,
            toggle,
            icon: Icon::Tanuki,
            hidden: false,
        })
    }

    pub fn update(&mut self, choice: Option<Icon>, hidden: bool) {
        let icon = choice.unwrap_or_default();
        if self.icon != icon {
            self.icon = icon;
            if let Err(error) = icon
                .image()
                .and_then(|image| self.handle.set_icon(Some(image)))
            {
                eprintln!("tanuki: could not update tray icon: {error}");
            }
        }
        if self.hidden != hidden {
            self.hidden = hidden;
            let label = if hidden { "Show pet" } else { "Hide pet" };
            if let Err(error) = self.toggle.set_text(label) {
                eprintln!("tanuki: could not update tray menu: {error}");
            }
        }
    }
}
