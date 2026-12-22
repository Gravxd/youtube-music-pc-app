use crate::models::AudioDeviceInfo;

#[cfg(windows)]
unsafe fn pwstr_to_string_and_free(pw: windows::core::PWSTR) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    let res = pw.to_string().ok();
    if !pw.is_null() {
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
    }
    res
}

#[cfg(windows)]
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        STGM_READ,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        let mut devices = Vec::new();

        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            let default_id = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .and_then(|d| d.GetId().ok())
                .and_then(|pw| pwstr_to_string_and_free(pw));

            if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                let count = collection.GetCount().unwrap_or(0);
                for i in 0..count {
                    if let Ok(dev) = collection.Item(i) {
                        let id = dev
                            .GetId()
                            .ok()
                            .and_then(|pw| pwstr_to_string_and_free(pw))
                            .unwrap_or_default();
                        let name = dev
                            .OpenPropertyStore(STGM_READ)
                            .ok()
                            .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName).ok())
                            .map(|prop| prop.to_string())
                            .unwrap_or_else(|| format!("Audio Device {}", i + 1));

                        let is_default = default_id.as_deref() == Some(id.as_str());
                        devices.push(AudioDeviceInfo {
                            id,
                            name,
                            is_default,
                        });
                    }
                }
            }
        }

        if should_uninit {
            CoUninitialize();
        }
        devices
    }
}

#[cfg(not(windows))]
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    vec![AudioDeviceInfo {
        id: "default".to_string(),
        name: "Default Output".to_string(),
        is_default: true,
    }]
}
