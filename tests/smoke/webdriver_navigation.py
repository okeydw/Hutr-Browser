import threading
from uuid import uuid4
from concurrent.futures import ThreadPoolExecutor

from selenium.common.exceptions import TimeoutException
from selenium.webdriver.common.action_chains import ActionChains
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.support.ui import WebDriverWait


PAGES = {
    "/jump": '<img src="/slow-page"><script>setTimeout(() => location.replace("/destination"), 70)</script>',
    "/history": '<title>First</title><iframe id="sub" src="/inner"></iframe>',
    "/destination": '<title>Second</title><p id="result">Arrived</p>',
    "/user-navigation": """<!doctype html><title>Before</title>
        <a href="/gated" id="link">Link</a>
        <form action="/gated" method="post"><input id="field" name="test"><button id="submit">Submit</button></form>
        <a href="#section" id="local">Anchor</a>
        <a href="/gated" id="cancel" onclick="event.preventDefault()">Cancel</a>
        <a href="/gated" id="new" target="_blank">New tab</a>
        <iframe id="sub" srcdoc="<a id='inner' href='/gated'>Frame</a>
        <a id='outer' target='_top' href='/gated'>Top</a>"></iframe>""",
}


def verify_history(driver, origin):
    assert driver.capabilities["pageLoadStrategy"] == "normal"
    driver.set_page_load_timeout(12)
    driver.get(origin + "/history")
    driver.execute_script("history.pushState({step:1}, '', '#step'); history.pushState({step:2}, '', '#step')")
    driver.back()
    assert driver.execute_script("return history.state.step") == 1
    driver.back()
    assert driver.current_url == origin + "/history"
    driver.forward()
    assert driver.execute_script("return history.state.step") == 1
    driver.get(origin + "/destination")
    driver.back()
    assert driver.title == "First" and driver.current_url == origin + "/history#step"
    driver.switch_to.frame(driver.find_element(By.ID, "sub"))
    driver.forward()
    assert driver.find_element(By.ID, "result").text == "Arrived"
    driver.forward()
    assert driver.current_url == origin + "/destination"
    driver.execute_script("document.title='Changed'")
    driver.refresh()
    assert driver.title == "Second"
    driver.back()
    driver.switch_to.frame(driver.find_element(By.ID, "sub"))
    driver.refresh()
    assert driver.execute_script("return window === top") is True
    assert driver.find_element(By.ID, "sub").is_displayed()
    home = driver.current_window_handle
    driver.switch_to.new_window("tab")
    try:
        driver.back()
        driver.forward()
        assert driver.current_url == "about:blank"
        driver.get(origin + "/destination")
        driver.get(origin + "/history")
        driver.back()
        assert driver.title == "Second"
    finally:
        driver.close()
        driver.switch_to.window(home)
    assert driver.title == "First"
    driver.set_page_load_timeout(4)
    driver.get(origin + "/jump")
    WebDriverWait(driver, 4).until(lambda d: d.title == "Second")
    driver.set_page_load_timeout(12)
    print("Back, forward, refresh, same-URL states, frames and independent tab history passed")


class LoadGate:
    def __init__(self):
        self.image_path = f"/image/{uuid4().hex}"
        self.html = threading.Event()
        self.image = threading.Event()
        self.requested = threading.Event()
        self.loading = threading.Event()

    def handle(self, request):
        if request.path == "/gated":
            self.requested.set()
            self.html.wait(10)
            request.respond(f'<title>Gated</title><script>history.replaceState(null,"","#ready")</script><img src="{self.image_path}">')
            return True
        if request.path == self.image_path:
            self.loading.set()
            self.image.wait(10)
            try:
                request.respond('<svg xmlns="http://www.w3.org/2000/svg"/>', "image/svg+xml")
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass
            return True
        return False

    def release(self):
        self.html.set()
        self.image.set()


def verify_strategy(driver, origin, server, strategy):
    assert driver.capabilities["pageLoadStrategy"] == strategy
    driver.set_page_load_timeout(6)
    with ThreadPoolExecutor(max_workers=1) as pool:
        for index in range(2):
            gate = LoadGate()
            server.gate = gate
            try:
                future = pool.submit(driver.get, origin + "/gated") if index == 0 else pool.submit(driver.refresh)
                assert gate.requested.wait(5), (strategy, index, "No HTML request")
                if strategy == "none":
                    future.result(timeout=3)
                elif index == 0:
                    assert not future.done()
                gate.html.set()
                assert gate.loading.wait(5), (strategy, index, "No image request", gate.image_path)
                if strategy == "eager":
                    future.result(timeout=3)
                    assert driver.execute_script("return document.readyState") == "interactive"
                elif strategy == "normal":
                    assert not future.done(), "Returned before the image finished"
                gate.image.set()
                future.result(timeout=5)
                WebDriverWait(driver, 5).until(lambda d: d.title == "Gated" and d.execute_script(
                    "return document.readyState === 'complete' && document.images[0]?.getAttribute('src') === arguments[0]",
                    gate.image_path))
            finally:
                gate.release()
                server.gate = None
    if strategy == "normal":
        server.gate = LoadGate()
        server.gate.html.set()
        driver.set_page_load_timeout(0.5)
        try:
            driver.refresh()
        except TimeoutException:
            assert server.gate.loading.is_set()
        else:
            raise AssertionError("Reload ignored pageLoad timeout")
        finally:
            server.gate.release()
            server.gate = None
        driver.set_page_load_timeout(10)
        driver.get(origin + "/destination")
        assert driver.title == "Second"
    driver.get(origin + "/history")
    WebDriverWait(driver, 5).until(lambda d: d.title == "First")
    driver.get(origin + "/destination")
    WebDriverWait(driver, 5).until(lambda d: d.title == "Second")
    driver.back()
    WebDriverWait(driver, 5).until(lambda d: d.title == "First")
    driver.forward()
    WebDriverWait(driver, 5).until(lambda d: d.title == "Second")
    print(f"Verified {strategy} navigation and reload with independently gated HTML and image")


def verify_input_navigation(driver, origin, server, strategy):
    driver.set_page_load_timeout(6)

    def reset():
        driver.switch_to.default_content()
        driver.get(origin + "/user-navigation")
        WebDriverWait(driver, 5).until(lambda d: d.title == "Before" and
                                      d.execute_script("return document.readyState") == "complete")

    def pending(future, reason):
        try:
            future.result(timeout=0.15)
        except TimeoutError:
            return
        raise AssertionError(f"{strategy} {case} returned before {reason}")

    with ThreadPoolExecutor(max_workers=1) as pool:
        cases = ["link", "submit", "field", "chain", "inner"]
        if strategy != "none":
            cases.append("outer")
        for case in cases:
            reset()
            if case in ("inner", "outer"):
                driver.switch_to.frame("sub")
            element = driver.find_element(By.ID, "link" if case == "chain" else case)
            gate = LoadGate()
            server.gate = gate
            try:
                if case == "field":
                    future = pool.submit(element.send_keys, "hello", Keys.ENTER)
                elif case == "chain":
                    future = pool.submit(ActionChains(driver).click(element).perform)
                else:
                    future = pool.submit(element.click)
                assert gate.requested.wait(4), (strategy, case, "No navigation")
                if strategy == "none":
                    future.result(timeout=2)
                else:
                    pending(future, "HTML")
                gate.html.set()
                assert gate.loading.wait(4), (strategy, case, "No image request")
                if strategy == "normal":
                    pending(future, "image")
                elif strategy == "eager":
                    future.result(timeout=3)
                    assert driver.execute_script("return document.readyState") == "interactive"
                gate.image.set()
                future.result(timeout=4)
                WebDriverWait(driver, 4).until(lambda d: d.execute_script(
                    "return document.title === 'Gated' && document.readyState === 'complete'"))
            finally:
                gate.release()
                server.gate = None
        reset()
        home = driver.current_window_handle
        handles = set(driver.window_handles)
        gate = LoadGate()
        server.gate = gate
        try:
            button = driver.find_element(By.ID, "new")
            future = pool.submit(button.click)
            assert gate.requested.wait(4)
            future.result(timeout=2)
            assert driver.current_window_handle == home and driver.title == "Before"
            opened = WebDriverWait(driver, 3).until(lambda d: set(d.window_handles) - handles)
        finally:
            gate.release()
            server.gate = None
        driver.switch_to.window(opened.pop())
        WebDriverWait(driver, 3).until(lambda d: d.title == "Gated")
        driver.close()
        driver.switch_to.window(home)
    reset()
    driver.find_element(By.ID, "cancel").click()
    assert driver.title == "Before"
    driver.find_element(By.ID, "local").click()
    WebDriverWait(driver, 3).until(lambda d: d.current_url.endswith("#section"))
    if strategy != "none":
        gate = LoadGate()
        server.gate = gate
        driver.set_page_load_timeout(0.5)
        try:
            driver.find_element(By.ID, "link").click()
        except TimeoutException:
            assert gate.requested.is_set()
        else:
            raise AssertionError("Link click ignored pageLoad timeout")
        finally:
            gate.release()
            server.gate = None
            driver.set_page_load_timeout(6)
        driver.get(origin + "/destination")
        assert driver.title == "Second"
    print(f"Input navigation passed for {strategy}", flush=True)
