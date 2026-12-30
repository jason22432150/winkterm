"""Restrict access to files containing MCP secrets before publishing their contents."""

from __future__ import annotations

import os
from pathlib import Path
import sys
import stat


def restrict_private_file(path: Path) -> None:
    """Enforce owner-only POSIX permissions or a protected Windows DACL.

    Windows chmod does not set the NTFS access control list. Grant only the
    current account and LocalSystem full file access, without inherited ACEs.
    Fail closed if protection cannot be applied.
    """
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink > 1 or (
        getattr(info, "st_file_attributes", 0) & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0)
    ):
        raise OSError("MCP credential path must be a regular file")
    if sys.platform != "win32":
        # Use a no-follow handle as well as lstat: a swapped symlink cannot
        # redirect the chmod to an unrelated file.
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            opened = os.fstat(fd)
            if not stat.S_ISREG(opened.st_mode) or opened.st_nlink > 1:
                raise OSError("MCP credential path must be a regular file")
            os.fchmod(fd, 0o600)
        finally:
            os.close(fd)
        return

    import ntsecuritycon
    import pywintypes
    import win32api
    import win32con
    import win32security

    try:
        token = win32security.OpenProcessToken(
            win32api.GetCurrentProcess(), win32con.TOKEN_QUERY
        )
        try:
            current_sid = win32security.GetTokenInformation(token, win32security.TokenUser)[0]
        finally:
            token.Close()
        system_sid = win32security.CreateWellKnownSid(win32security.WinLocalSystemSid, None)
        acl = win32security.ACL()
        acl.AddAccessAllowedAce(win32security.ACL_REVISION, ntsecuritycon.FILE_ALL_ACCESS, current_sid)
        if current_sid != system_sid:
            acl.AddAccessAllowedAce(win32security.ACL_REVISION, ntsecuritycon.FILE_ALL_ACCESS, system_sid)
        win32security.SetNamedSecurityInfo(
            str(path),
            win32security.SE_FILE_OBJECT,
            win32security.DACL_SECURITY_INFORMATION | win32security.PROTECTED_DACL_SECURITY_INFORMATION,
            None, None, acl, None,
        )
    except pywintypes.error as exc:
        raise OSError("could not restrict MCP credential file permissions") from exc
