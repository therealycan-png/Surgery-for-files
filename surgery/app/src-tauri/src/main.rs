// Desktop entry point, for development only. The shipped app is Android.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    surgery_app_lib::run()
}
