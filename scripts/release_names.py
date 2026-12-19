"""Names shared by packaging, installer smoke tests and release verification."""


def package_name(tag, os_name, arch):
    suffix = {"macos": ".dmg", "windows": "-portable.exe", "linux": ".zip"}[os_name]
    return f"LiteText-{tag}-{os_name}-{arch}{suffix}"


def installer_name(tag, arch):
    return f"LiteText-{tag}-windows-{arch}-setup.exe"
