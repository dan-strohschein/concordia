//! M21 21.58: reading the OS's version and the CPU's brand from the files Linux keeps them in.

use concordia_core::machine::{cpu_brand, os_name, parse_cpuinfo, parse_os_release};

#[test]
fn os_release_gives_its_pretty_name_else_name_and_version() {
    let text = "NAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\nPRETTY_NAME=\"Ubuntu 26.04 LTS\"\n";
    assert_eq!(parse_os_release(text).as_deref(), Some("Ubuntu 26.04 LTS"));
    let bare = "NAME=Arch\nID=arch\n";
    assert_eq!(parse_os_release(bare).as_deref(), Some("Arch"));
    let versioned = "NAME=\"Fedora\"\nVERSION_ID=43\nPRETTY_NAME=\"\"\n";
    assert_eq!(parse_os_release(versioned).as_deref(), Some("Fedora 43"));
    assert_eq!(parse_os_release("ID=x\n"), None);
}

#[test]
fn cpuinfo_gives_the_first_model_name_else_the_hardware() {
    let x86 =
        "processor\t: 0\nmodel name\t: Some CPU @ 3.0GHz\n\nprocessor\t: 1\nmodel name\t: Other\n";
    assert_eq!(parse_cpuinfo(x86).as_deref(), Some("Some CPU @ 3.0GHz"));
    let arm = "processor\t: 0\nBogoMIPS\t: 48.00\nHardware\t: Some SoC\n";
    assert_eq!(parse_cpuinfo(arm).as_deref(), Some("Some SoC"));
    assert_eq!(parse_cpuinfo("processor : 0\n"), None);
}

#[test]
fn this_machine_has_a_name_and_on_linux_a_cpu() {
    assert!(!os_name().is_empty());
    if cfg!(target_os = "linux") {
        assert!(!cpu_brand().is_empty());
    }
}
