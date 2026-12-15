from selenium.common.exceptions import InvalidArgumentException, NoSuchWindowException
from selenium.webdriver.remote.command import Command
from selenium.webdriver.support.ui import WebDriverWait


def verify_names(driver, origin):
    home = driver.current_window_handle
    driver.get(origin + "/tab")
    driver.execute_script("window.name = 'home'; const f = document.createElement('iframe'); f.name = 'child'; document.body.append(f)")
    driver.switch_to.new_window("tab")
    other = driver.current_window_handle
    driver.get(origin + "/tab")
    name = "Почта '24' / отчёт"
    driver.execute_script("window.name = arguments[0]", name)

    def switch(target):
        if "hutr:runtime" in driver.capabilities:
            assert driver.execute(Command.SWITCH_TO_WINDOW, {"handle": target})["value"] is None
        else:
            driver.switch_to.window(target)

    def missing(target):
        try:
            switch(target)
        except NoSuchWindowException:
            return
        raise AssertionError(f"Unknown window was accepted: {target}")

    try:
        switch("home")
        assert driver.current_window_handle == home
        driver.switch_to.frame("child")
        if "hutr:runtime" in driver.capabilities:
            for candidate in ["child", "HOME", "nonexistent", ""]:
                missing(candidate)
                assert driver.current_window_handle == home
                assert driver.execute_script("return window.name") == "child"
        switch(name)
        assert driver.current_window_handle == other
        assert driver.execute_script("return window === window.top")
        driver.execute_script("window.name = arguments[0]", home)
        switch(home)
        assert driver.current_window_handle == home
        missing(name)
        assert driver.current_window_handle == home
        driver.switch_to.window(other)
        driver.execute_script("window.name = 'renamed'")
        driver.switch_to.window("home")
        driver.switch_to.window("renamed")
        assert driver.current_window_handle == other
        if "hutr:runtime" in driver.capabilities:
            driver.execute_script("window.name = 'home'")
            switch("home")
            assert driver.current_window_handle == other
            switch(home)
            switch("home")
            assert driver.current_window_handle == home
            switch(other)
            driver.execute_script("window.name = 'renamed'")
            driver.execute_script("window.nameReads = 0; Object.defineProperty(window, 'name', {get(){window.nameReads++; return 'page alias'}})")
            switch(home)
            missing("page alias")
            switch("renamed")
            assert driver.current_window_handle == other
            assert driver.execute_script("return window.nameReads") == 0
            driver.execute_script("alert('window check')")
            assert driver.switch_to.alert.text == "window check"
            switch("home")
            assert driver.current_window_handle == home
            switch(other)
            assert driver.switch_to.alert.text == "window check"
            driver.switch_to.alert.dismiss()
        driver.close()
        if "hutr:runtime" in driver.capabilities:
            switch("home")
        else:
            switch(home)
        missing("renamed")
        assert driver.current_window_handle == home
        print("Window names, handle precedence, renaming, frames and closed tabs passed")
    finally:
        if other in driver.window_handles:
            driver.switch_to.window(other)
            driver.close()
        driver.switch_to.window(home)
        driver.execute_script("window.name = ''")


def verify_rect(driver):
    assert driver.capabilities["setWindowRect"] is True
    initial = driver.get_window_rect()
    assert set(initial) == {"x", "y", "width", "height"}
    assert all(type(v) is int for v in initial.values())
    original = driver.current_window_handle
    try:
        rect = driver.set_window_rect(x=16, y=24, width=670, height=470)
        assert rect == {"width": 670, "height": 470, "x": 16, "y": 24}, rect
        driver.set_window_size(710, 480)
        assert driver.get_window_position() == {"x": 16, "y": 24}
        driver.set_window_position(20, 32)
        assert driver.get_window_size() == {"width": 710, "height": 480}
        expected = {"x": 20, "y": 32, "width": 710, "height": 480}
        assert driver.get_window_rect() == expected
        assert driver.execute_script("return [outerWidth, outerHeight]") == [710, 480]
        assert driver.execute(Command.SET_WINDOW_RECT, {"width": 800})["value"] == expected
        for bad in [{"width": -1, "height": 480}, {"x": "1", "y": 2}, {"x": 2**31, "y": 40}]:
            try:
                driver.execute(Command.SET_WINDOW_RECT, bad)
            except InvalidArgumentException:
                pass
            else:
                raise AssertionError(f"Bad window rect accepted: {bad}")
            assert driver.get_window_rect() == expected

        driver.switch_to.new_window("tab")
        assert driver.get_window_rect() == expected
        driver.set_window_size(690, 450)
        driver.switch_to.window(original)
        shared = driver.get_window_rect()
        assert shared["width"] == 690 and shared["height"] == 450
        driver.switch_to.window(next(h for h in driver.window_handles if h != original))
        driver.close()
        try:
            driver.get_window_rect()
        except NoSuchWindowException:
            pass
        else:
            raise AssertionError("Closed tab still controlled window geometry")
        driver.switch_to.window(original)
        driver.switch_to.new_window("window")
        driver.set_window_rect(x=10, y=20, width=650, height=420)
        other = driver.current_window_handle
        driver.switch_to.window(original)
        assert driver.get_window_rect() == shared
        driver.switch_to.window(other)
        assert driver.get_window_size() == {"width": 650, "height": 420}
        driver.close()
        driver.switch_to.window(original)

        driver.maximize_window()
        expanded = driver.get_window_rect()
        assert expanded["width"] >= 690 and expanded["height"] >= 450, expanded
        driver.maximize_window()
        assert driver.get_window_rect() == expanded
        driver.fullscreen_window()
        full = driver.get_window_rect()
        assert full["width"] >= expanded["width"] and full["height"] >= expanded["height"], full
        driver.minimize_window()
        wait = WebDriverWait(driver, 4)
        wait.until(lambda d: d.execute_script("return document.hidden"))
        assert driver.set_window_rect(**expected) == expected
        wait.until(lambda d: d.execute_script("return !document.hidden"))
        print(f"Window geometry, tabs, independent windows, maximize, fullscreen, minimize and restore passed ({full})")
    finally:
        if original in driver.window_handles:
            driver.switch_to.window(original)
            driver.set_window_rect(**initial)
