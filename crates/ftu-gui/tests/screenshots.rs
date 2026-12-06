//! Renders the interface to PNG files for review. Needs a GPU and downloads map tiles, so it is
//! not part of the normal test run:
//!
//! ```sh
//! FTU_SCREENSHOT_DIR=/some/folder cargo test -p ftu-gui --test screenshots -- --ignored
//! ```

#![allow(clippy::unwrap_used)]

mod support;

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use eframe::egui;
use egui_kittest::{Harness, kittest::Queryable};
use ftu_core::config::{Config, Theme};
use ftu_gui::{
    app::{App, Options, Screen},
    views::onboarding::Form,
};

fn render(
    directory: &std::path::Path,
    name: &str,
    theme: Theme,
    size: [f32; 2],
    prepare: impl FnOnce(&mut Harness<'_, App>),
) {
    let options = Options {
        config: Config {
            theme,
            ..support::config()
        },
        online: true,
        tile_cache: Some(directory.join("tile-cache")),
        config_problem: None,
    };
    let remote = Rc::new(RefCell::new(None));
    let slot = remote.clone();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(size))
        .with_pixels_per_point(1.0)
        // The harness applies its own theme after creating the application.
        .with_theme(match theme {
            Theme::Light => egui::Theme::Light,
            _ => egui::Theme::Dark,
        })
        .wgpu()
        .build_eframe(move |cc| {
            let (app, remote) = support::app(&cc.egui_ctx, options);
            support::populate(&remote);
            *slot.borrow_mut() = Some(remote);
            app
        });
    harness.run_steps(4);
    prepare(&mut harness);
    // Give map tiles time to arrive.
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(100));
        harness.run_steps(1);
    }
    let image = harness.render().unwrap();
    image.save(directory.join(format!("{name}.png"))).unwrap();
}

#[test]
#[ignore = "writes screenshots; needs a GPU and network access"]
fn screenshots() {
    let directory = PathBuf::from(
        std::env::var_os("FTU_SCREENSHOT_DIR").expect("set FTU_SCREENSHOT_DIR to a folder"),
    );
    std::fs::create_dir_all(&directory).unwrap();
    let wide = [1280.0, 800.0];

    render(&directory, "1-main-dark", Theme::Dark, wide, |_| {});
    render(&directory, "2-main-light", Theme::Light, wide, |_| {});
    render(&directory, "3-no-gps-dark", Theme::Dark, wide, |h| {
        h.state_mut().queue.select(2);
    });
    render(&directory, "4-title-suggestions", Theme::Light, wide, |h| {
        h.state_mut().queue.select(1);
        h.run_steps(2);
        h.get_by_role(egui::accesskit::Role::TextInput).focus();
        h.run_steps(2);
        h.get_by_role(egui::accesskit::Role::TextInput)
            .type_text("mor");
        h.run_steps(2);
    });
    render(&directory, "5-settings-dark", Theme::Dark, wide, |h| {
        h.get_by_label("Settings (Ctrl+,)").click();
        h.run_steps(2);
    });
    render(&directory, "6-onboarding-light", Theme::Light, wide, |h| {
        h.state_mut().screen = Screen::Onboarding(Form {
            instance: "fit.example.org".into(),
            remember: true,
            ..Form::default()
        });
    });
    render(&directory, "8-password-dialog", Theme::Dark, wide, |h| {
        h.state_mut().password_prompt = Some(Form {
            instance: "fit.example.org".into(),
            email: "alex@example.test".into(),
            remember: true,
            ..Form::default()
        });
    });
    render(
        &directory,
        "7-minimum-size",
        Theme::Dark,
        [940.0, 600.0],
        |h| {
            h.state_mut().queue.select(3);
        },
    );
}
