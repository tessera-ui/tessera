use tessera_components::md3::{
    surface::surface,
    text::text,
    theme::{MaterialTheme, material_theme},
};
use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{Modifier, tessera};

// Uncomment to follow the system light/dark appearance and update the system bars:
// use tessera_ui::{
//     Color, SystemBarsAppearance, SystemBarsController, SystemTheme, SystemThemeController,
// };

#[tessera]
pub fn app() {
    // To follow the system appearance, derive the final theme and system bar style:
    // let dark = SystemThemeController::current().theme() == Some(SystemTheme::Dark);
    // let theme = MaterialTheme::from_seed(Color::from_rgb_u8(0x67, 0x50, 0xA4), dark);
    // SystemBarsController::current().set_appearance(if dark {
    //     SystemBarsAppearance::Dark
    // } else {
    //     SystemBarsAppearance::Light
    // });
    //
    // Then provide that theme:
    // material_theme().theme(move || theme.clone()).child(|| { ... });
    material_theme()
        .theme(|| MaterialTheme::default())
        .child(|| {
            surface()
                .modifier(Modifier::new().fill_max_size())
                .child(|| {
                    text("Hello Tessera!");
                });
        });
}
