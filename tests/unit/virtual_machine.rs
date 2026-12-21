use super::*;

fn value_of<'a>(args: &'a [String], key: &str) -> &'a str {
    let idx = args.iter().position(|v| v == key).unwrap();
    &args[idx + 1]
}

#[test]
fn no_host_bridges_or_software_fallback() {
    for online in [false, true] {
        let args = arguments_for("windows", "x86_64", GuestArch::X86_64, "vmlinuz", online, 4096, 2).unwrap();
        assert_eq!(value_of(&args, "-accel"), "whpx");
        assert_eq!(value_of(&args, "-display"), "sdl,gl=off");
        assert_eq!(value_of(&args, "-L"), "share");
        assert_eq!(value_of(&args, "-monitor"), "none");
        assert_eq!(
            value_of(&args, "-nic"),
            if online {
                "user,model=virtio-net-pci"
            } else {
                "none"
            }
        );
        for flag in [
            "-fsdev", "-virtfs", "-drive", "-hda", "-usb", "-vnc", "-spice", "-chardev", "-qmp",
        ] {
            assert!(!args.iter().any(|a| a == flag));
        }
    }
    let linux_args = arguments_for("linux", "x86_64", GuestArch::X86_64, "vmlinuz", false, 4096, 2).unwrap();
    assert_eq!(value_of(&linux_args, "-accel"), "kvm");
    assert!(linux_args.iter().any(|a| a == "-sandbox"));
    assert!(arguments_for("windows", "x86_64", GuestArch::X86_64, "vmlinuz", false, 0, 2).is_err());
    assert!(arguments_for("windows", "x86_64", GuestArch::X86_64, "vmlinuz", false, 4096, 100).is_err());
    assert!(arguments_for("windows", "x86_64", GuestArch::Aarch64, "vmlinuz-arm64", false, 4096, 2).is_err());
}

#[test]
fn macos_apple_silicon_and_intel_arguments() {
    let arm_native = arguments_for("macos", "aarch64", GuestArch::Aarch64, "vmlinuz-arm64", false, 4096, 4).unwrap();
    assert_eq!(value_of(&arm_native, "-machine"), "virt");
    assert_eq!(value_of(&arm_native, "-cpu"), "host");
    assert_eq!(value_of(&arm_native, "-accel"), "hvf");
    assert_eq!(value_of(&arm_native, "-display"), "cocoa");
    assert!(arm_native.iter().any(|a| a == "virtio-gpu-pci"));
    assert!(arm_native.iter().any(|a| a == "usb-kbd"));
    assert!(value_of(&arm_native, "-append").contains("console=ttyAMA0"));

    let arm_emulated_x86 = arguments_for("macos", "aarch64", GuestArch::X86_64, "vmlinuz", true, 6144, 2).unwrap();
    assert_eq!(value_of(&arm_emulated_x86, "-machine"), "q35");
    assert_eq!(value_of(&arm_emulated_x86, "-cpu"), "max");
    assert_eq!(value_of(&arm_emulated_x86, "-accel"), "tcg,thread=multi,tb-size=512");
    assert_eq!(value_of(&arm_emulated_x86, "-display"), "cocoa");
    assert!(value_of(&arm_emulated_x86, "-append").contains("console=ttyS0"));

    let intel_native = arguments_for("macos", "x86_64", GuestArch::X86_64, "vmlinuz", false, 8192, 4).unwrap();
    assert_eq!(value_of(&intel_native, "-machine"), "q35");
    assert_eq!(value_of(&intel_native, "-cpu"), "host");
    assert_eq!(value_of(&intel_native, "-accel"), "hvf");
    assert_eq!(value_of(&intel_native, "-display"), "cocoa");
}

#[test]
fn detects_guest_kernel_architecture() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("guest.cpio.gz"), b"initrd").unwrap();

    let mut arm_header = vec![0u8; 128];
    arm_header[0x38..0x3c].copy_from_slice(b"ARM\x64");
    std::fs::write(root.join("vmlinuz"), &arm_header).unwrap();
    assert_eq!(detect_guest_arch(root).unwrap(), (GuestArch::Aarch64, "vmlinuz"));

    let mut x86_header = vec![0u8; 520];
    x86_header[0x202..0x206].copy_from_slice(b"HdrS");
    std::fs::write(root.join("vmlinuz"), &x86_header).unwrap();
    assert_eq!(detect_guest_arch(root).unwrap(), (GuestArch::X86_64, "vmlinuz"));

    std::fs::write(root.join("vmlinuz-arm64"), &arm_header).unwrap();
    assert_eq!(detect_guest_arch(root).unwrap(), (GuestArch::Aarch64, "vmlinuz-arm64"));
}

#[test]
fn missing_guest_fails_closed() {
    assert!(command(tempfile::tempdir().unwrap().path(), GuestArch::X86_64, true).is_err());
}
