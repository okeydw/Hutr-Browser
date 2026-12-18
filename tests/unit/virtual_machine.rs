use super::*;

#[test]
#[cfg(target_arch = "x86_64")]
fn no_host_bridges_or_software_fallback() {
    for online in [false, true] {
        let args = arguments(online, 4096, 2).unwrap();
        let value = |key| &args[args.iter().position(|v| v == key).unwrap() + 1];
        assert_eq!(value("-accel"), if cfg!(windows) { "whpx" } else { "kvm" });
        assert_eq!(value("-monitor"), "none");
        assert_eq!(
            value("-nic"),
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
    assert!(arguments(false, 0, 2).is_err());
    assert!(arguments(false, 4096, 100).is_err());
}

#[test]
fn missing_guest_fails_closed() {
    assert!(command(tempfile::tempdir().unwrap().path()).is_err());
}
