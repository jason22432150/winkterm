"""Platform-native assertions for secret-bearing test files."""
from pathlib import Path
import stat
import sys


def assert_private_file(path: Path) -> None:
    if sys.platform != "win32":
        assert stat.S_IMODE(path.stat().st_mode) == 0o600
        return

    import win32api
    import win32con
    import win32security
    token = win32security.OpenProcessToken(win32api.GetCurrentProcess(), win32con.TOKEN_QUERY)
    try:
        current = win32security.GetTokenInformation(token, win32security.TokenUser)[0]
    finally:
        token.Close()
    current_sid = win32security.ConvertSidToStringSid(current)
    sd = win32security.GetNamedSecurityInfo(
        str(path), win32security.SE_FILE_OBJECT, win32security.DACL_SECURITY_INFORMATION
    )
    control, _ = sd.GetSecurityDescriptorControl()
    assert control & 0x1000, "DACL is not protected from inherited permissions"
    dacl = sd.GetSecurityDescriptorDacl()
    assert dacl is not None
    assert dacl.GetAceCount() in (1, 2)
    allowed = set()
    for index in range(dacl.GetAceCount()):
        (ace_type, flags), access_mask, sid = dacl.GetAce(index)
        assert ace_type == win32security.ACCESS_ALLOWED_ACE_TYPE
        assert flags == 0
        assert access_mask & 0x0001 and access_mask & 0x0002, "owner needs read/write"
        allowed.add(win32security.ConvertSidToStringSid(sid))
    assert allowed == {current_sid, "S-1-5-18"}, f"Unexpected file access principals: {allowed}"
