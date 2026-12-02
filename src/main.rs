#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod loader;
mod platform;
mod view;

fn main() {
    if let Err(error) = run() {
        platform::show_error(&error);
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if platform::handle_registration_cli(&args) {
        return Ok(());
    }
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let initial = platform::image_argument(&args, &directory);
    let instance = match platform::start_instance(initial.clone())? {
        platform::InstanceStatus::Primary(instance) => instance,
        platform::InstanceStatus::Forwarded => return Ok(()),
    };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .map_err(|error| error.to_string())?;
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Simple Image Viewer")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 440.0])
            .with_icon(icon),
        ..Default::default()
    };
    configure_renderer(&mut options);
    eframe::run_native(
        "Simple Image Viewer",
        options,
        Box::new(move |creation| {
            Ok(Box::new(app::ViewerApp::new(
                &creation.egui_ctx,
                Some(instance),
                initial,
            )?))
        }),
    )
    .map_err(|error| error.to_string())
}

#[cfg(windows)]
fn configure_renderer(options: &mut eframe::NativeOptions) {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    // FXC ships with Windows 10/11; never probe external DXC/Agility SDK DLLs.
    setup.instance_descriptor.backend_options.dx12 = wgpu::Dx12BackendOptions {
        shader_compiler: wgpu::Dx12Compiler::Fxc,
        ..Default::default()
    };
    setup.power_preference = wgpu::PowerPreference::LowPower;
    options.renderer = eframe::Renderer::Wgpu;
    options.wgpu_options = eframe::WgpuConfiguration {
        surface: eframe::SurfaceConfig::LOW_LATENCY,
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    };
}

#[cfg(not(windows))]
fn configure_renderer(options: &mut eframe::NativeOptions) {
    options.renderer = eframe::Renderer::Glow;
}
