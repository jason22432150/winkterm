from backend.api.routes import SettingsModel
from desktop.webview_app import WindowAPI

def test_terminal_font_preferences_support_partial_save():
    assert SettingsModel(terminal_font_family="MesloLGS NF", terminal_font_size=18).model_dump(exclude_none=True) == {"terminal_font_family": "MesloLGS NF", "terminal_font_size": 18}
    assert SettingsModel(terminal_font_family="", terminal_font_size=0).model_dump(exclude_none=True) == {"terminal_font_family": "", "terminal_font_size": 0}

def test_native_font_enumeration_returns_family_names():
    families = WindowAPI().get_font_families()
    assert isinstance(families, list)
    assert all(isinstance(v, str) and v.strip() for v in families)
    assert len(families) == len(set(families))
