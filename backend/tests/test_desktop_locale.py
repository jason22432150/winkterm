from desktop.webview_app import get_loading_html


def test_loading_screen_uses_explicit_desktop_locale():
    assert '<div class="status">正在啟動服務...</div>' in get_loading_html("zh-TW")
    assert '<div class="status">正在启动服务...</div>' in get_loading_html("zh")
    assert '<div class="status">Starting service...</div>' in get_loading_html("en")
