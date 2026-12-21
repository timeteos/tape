//! What the telemetry ping says of the machine that the system tells any
//! program: its model, processor and memory. Linux reads `/proc` and the
//! firmware's DMI table, Android its system properties, macOS and iOS
//! `sysctl`. What cannot be read is left out.

#[derive(Debug, Default)]
pub(super) struct Hardware {
    /// e.g. "samsung SM-G960F", "iPhone15,2", "Mac14,2", "Dell Inc. XPS 14".
    pub(super) device_model: Option<String>,
    /// The processor, or a phone's chip, e.g. "Samsung Exynos 9810".
    pub(super) cpu: Option<String>,
    /// All of them, even those the system turned off for now.
    pub(super) cpu_cores: Option<u32>,
    pub(super) memory_bytes: Option<u64>,
}

/// The cores this process may use now: on Linux and Android, fewer than the
/// machine has when the system turned some off.
fn usable_cores() -> Option<u32> {
    std::thread::available_parallelism()
        .ok()
        .map(|cores| cores.get() as u32)
}

#[cfg(target_os = "linux")]
impl Hardware {
    pub(super) fn read() -> Self {
        let dmi = |name: &str| std::fs::read_to_string(format!("/sys/class/dmi/id/{name}")).ok();
        Self {
            device_model: dmi("sys_vendor").and_then(|vendor| {
                dmi_model(
                    &vendor,
                    &dmi("product_name")?,
                    dmi("product_version").as_deref(),
                )
            }),
            cpu: std::fs::read_to_string("/proc/cpuinfo")
                .ok()
                .and_then(|info| cpu_model_name(&info)),
            cpu_cores: possible_cores().or_else(usable_cores),
            memory_bytes: proc_memory_bytes(),
        }
    }
}

#[cfg(target_os = "android")]
impl Hardware {
    pub(super) fn read() -> Self {
        let model = [
            property(c"ro.product.manufacturer"),
            property(c"ro.product.model"),
        ];
        Self {
            device_model: joined(model.iter().flatten().map(String::as_str)),
            cpu: android_chip(
                property(c"ro.soc.manufacturer").as_deref(),
                property(c"ro.soc.model").as_deref(),
                property(c"ro.hardware").as_deref(),
            ),
            cpu_cores: possible_cores().or_else(usable_cores),
            memory_bytes: proc_memory_bytes(),
        }
    }
}

#[cfg(target_vendor = "apple")]
impl Hardware {
    pub(super) fn read() -> Self {
        // iOS names the device in `hw.machine` ("iPhone15,2"), macOS in
        // `hw.model` ("Mac14,2"; `hw.machine` is only "arm64" there).
        let model = if cfg!(target_os = "ios") {
            c"hw.machine"
        } else {
            c"hw.model"
        };
        Self {
            device_model: sysctl_text(model),
            cpu: sysctl_text(c"machdep.cpu.brand_string"),
            cpu_cores: usable_cores(),
            memory_bytes: sysctl_u64(c"hw.memsize"),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
impl Hardware {
    pub(super) fn read() -> Self {
        Self {
            cpu_cores: usable_cores(),
            ..Self::default()
        }
    }
}

/// The words that are not empty, separated by spaces.
#[cfg(any(test, target_os = "linux", target_os = "android"))]
fn joined<'a>(words: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let words: Vec<&str> = words
        .into_iter()
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The maker and the product. Lenovo puts its machine type in the product
/// ("21KC0012FR") and the name people know in the version ("ThinkPad X1
/// Carbon Gen 12").
#[cfg(any(test, target_os = "linux"))]
fn dmi_model(vendor: &str, product: &str, version: Option<&str>) -> Option<String> {
    let product = match version {
        Some(version) if vendor.trim() == "LENOVO" && !version.trim().is_empty() => version,
        _ => product,
    };
    joined([vendor, product])
}

/// The first processor's "model name"; ARM processors have none.
#[cfg(any(test, target_os = "linux"))]
fn cpu_model_name(cpuinfo: &str) -> Option<String> {
    let line = cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))?;
    joined([line.split_once(':')?.1])
}

/// The chip's maker and model (Android 12 and later), else the hardware's
/// name ("samsungexynos9810").
#[cfg(any(test, target_os = "android"))]
fn android_chip(
    manufacturer: Option<&str>,
    model: Option<&str>,
    hardware: Option<&str>,
) -> Option<String> {
    match model {
        Some(model) if !model.trim().is_empty() => joined([manufacturer.unwrap_or(""), model]),
        _ => joined([hardware?]),
    }
}

/// The cores the kernel knows, on or off (`/sys/devices/system/cpu/possible`).
#[cfg(any(target_os = "linux", target_os = "android"))]
fn possible_cores() -> Option<u32> {
    core_count(&std::fs::read_to_string("/sys/devices/system/cpu/possible").ok()?)
}

/// The cores a kernel CPU list names: "0-7" is 8, "0-3,6" is 5.
#[cfg(any(test, target_os = "linux", target_os = "android"))]
fn core_count(list: &str) -> Option<u32> {
    let mut count = 0;
    for range in list.trim().split(',') {
        count += match range.split_once('-') {
            Some((first, last)) => {
                let first = first.parse::<u32>().ok()?;
                last.parse::<u32>().ok()?.checked_sub(first)? + 1
            }
            None => {
                range.parse::<u32>().ok()?;
                1
            }
        };
    }
    (count > 0).then_some(count)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn proc_memory_bytes() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(target_os = "android")]
fn property(name: &std::ffi::CStr) -> Option<String> {
    let mut value = [0 as libc::c_char; libc::PROP_VALUE_MAX as usize];
    // SAFETY: `value` has the PROP_VALUE_MAX bytes the system writes at
    // most, its terminating NUL included.
    let length = unsafe { libc::__system_property_get(name.as_ptr(), value.as_mut_ptr()) };
    if length <= 0 {
        return None;
    }
    // SAFETY: the system wrote a NUL-terminated string into `value`.
    let text = unsafe { std::ffi::CStr::from_ptr(value.as_ptr()) };
    joined([text.to_string_lossy().as_ref()])
}

#[cfg(target_vendor = "apple")]
fn sysctl_text(name: &std::ffi::CStr) -> Option<String> {
    let mut size = 0;
    // SAFETY: with no buffer, `sysctlbyname` only writes the value's size.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut bytes = vec![0u8; size];
    // SAFETY: `bytes` has the `size` bytes `size` says.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    bytes.truncate(size);
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(target_vendor = "apple")]
fn sysctl_u64(name: &std::ffi::CStr) -> Option<u64> {
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: `value` has room for the 64-bit integer `size` says.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && size == std::mem::size_of::<u64>()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_laptop_is_its_maker_and_product() {
        assert_eq!(
            dmi_model("Dell Inc.\n", "XPS 14 DA14260\n", Some("\n")).as_deref(),
            Some("Dell Inc. XPS 14 DA14260")
        );
        assert_eq!(
            dmi_model(
                "LENOVO\n",
                "21KC0012FR\n",
                Some("ThinkPad X1 Carbon Gen 12\n")
            )
            .as_deref(),
            Some("LENOVO ThinkPad X1 Carbon Gen 12")
        );
        assert_eq!(dmi_model("", " ", None), None);
    }

    #[test]
    fn the_processor_is_the_first_model_name() {
        let cpuinfo = "processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name\t: Intel(R) Core(TM) Ultra X7 358H\n\nprocessor\t: 1\nmodel name\t: other\n";
        assert_eq!(
            cpu_model_name(cpuinfo).as_deref(),
            Some("Intel(R) Core(TM) Ultra X7 358H")
        );
        assert_eq!(cpu_model_name("processor\t: 0\nBogoMIPS\t: 48.00\n"), None);
    }

    #[test]
    fn a_cpu_list_counts_every_core_it_names() {
        assert_eq!(core_count("0-7\n"), Some(8));
        assert_eq!(core_count("0"), Some(1));
        assert_eq!(core_count("0-3,6"), Some(5));
        assert_eq!(core_count(""), None);
        assert_eq!(core_count("7-0"), None);
    }

    #[test]
    fn a_phone_s_chip_is_its_soc_else_its_hardware() {
        assert_eq!(
            android_chip(Some("Qualcomm"), Some("SM8650"), Some("qcom")).as_deref(),
            Some("Qualcomm SM8650")
        );
        // The Galaxy S9, on an Android without `ro.soc.model`.
        assert_eq!(
            android_chip(Some("Samsung"), Some(""), Some("samsungexynos9810")).as_deref(),
            Some("samsungexynos9810")
        );
        assert_eq!(android_chip(None, None, None), None);
    }
}
