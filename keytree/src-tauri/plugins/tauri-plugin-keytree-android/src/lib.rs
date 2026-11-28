use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

pub mod models;

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

#[cfg(desktop)]
use desktop::KeyTreeAndroid;
#[cfg(mobile)]
use mobile::KeyTreeAndroid;

pub trait KeyTreeAndroidExt<R: Runtime> {
    fn keytree_android(&self) -> &KeyTreeAndroid<R>;
}

impl<R: Runtime, T: Manager<R>> KeyTreeAndroidExt<R> for T {
    fn keytree_android(&self) -> &KeyTreeAndroid<R> {
        self.state::<KeyTreeAndroid<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("keytree-android")
        .setup(|app, api| {
            #[cfg(mobile)]
            let bridge = mobile::init(app, api)?;
            #[cfg(desktop)]
            let bridge = desktop::init(app, api)?;
            app.manage(bridge);
            Ok(())
        })
        .build()
}
