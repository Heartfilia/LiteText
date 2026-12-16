"""Names shared by packaging, installer smoke tests and release verification."""


def package_name(tag, os_name, arch):
    suffix = {"macos": ".dmg", "windows": "-portable.exe", "linux": ".zip"}[os_name]
    return f"LiteText-{tag}-{os_name}-{arch}{suffix}"


def installer_name(tag, arch):
    return f"LiteText-{tag}-windows-{arch}-setup.exe"


def compatibility_name(os_name, arch):
    # Older updaters use an unversioned URL, including on ARM. They never run Setup.
    old_arch = {"amd64": "x64", "arm64": "arm64"}[arch]
    extension = {"macos": "dmg", "windows": "exe", "linux": "zip"}[os_name]
    return f"LiteText-{os_name}-{old_arch}.{extension}"
