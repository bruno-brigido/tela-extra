#![windows_subsystem = "windows"]
mod atualiza;
mod captura;
mod comum;
mod monitor;
mod rede;
mod toque;
mod ui;
mod usb;
mod video;

use comum::*;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::Media::timeBeginPeriod;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION};

fn main() {
    unsafe {
        let _m = CreateMutexW(None, false, w!("Global\\TelaExtraServidor"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            MessageBoxW(None, w!("O Tela Extra já está aberto."), w!("Tela Extra"), MB_ICONINFORMATION);
            return;
        }
        timeBeginPeriod(1);
    }
    std::panic::set_hook(Box::new(|i| log(format!("falha interna: {i}"))));
    log(format!("Tela Extra {} iniciado", atualiza::VERSAO));
    let atualizou = atualiza::ao_abrir();
    let falha = rede::iniciar().err().map(|e| { log(e.to_string()); e.to_string() });
    usb::iniciar();
    let ic = eframe::icon_data::from_png_bytes(include_bytes!("../res/icone.png")).unwrap_or_default();
    let op = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_title("Tela Extra").with_inner_size([500.0, 720.0]).with_min_inner_size([420.0, 480.0]).with_icon(ic),
        ..Default::default()
    };
    let r = eframe::run_native("Tela Extra", op, Box::new(move |cc| {
        ui::estilo(&cc.egui_ctx);
        let _ = app().ui.set(cc.egui_ctx.clone());
        Ok(Box::new(ui::Janela::nova(falha, atualizou)))
    }));
    if let Err(e) = r {
        log(format!("janela: {e}"));
        let t = largo(&format!("Não consegui abrir a janela: {e}\n\nAtualize o driver da placa de vídeo."));
        unsafe { MessageBoxW(None, windows::core::PCWSTR(t.as_ptr()), w!("Tela Extra"), MB_ICONERROR); }
    }
}
