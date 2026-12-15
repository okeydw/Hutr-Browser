from base64 import encodebytes
from io import BytesIO
from pathlib import Path
from random import Random
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZIP_DEFLATED

from selenium.common.exceptions import (
    ElementNotInteractableException,
    InvalidArgumentException,
    StaleElementReferenceException,
    WebDriverException,
)
from selenium.webdriver.common.by import By
from selenium.webdriver.remote.command import Command
from selenium.webdriver.remote.file_detector import UselessFileDetector
from selenium.webdriver.support.ui import WebDriverWait


PAGE = """<!doctype html><meta charset="utf-8">
<form>
  <input id="single" name="document" type="file">
  <input id="multiple" type="file" multiple>
  <input id="hidden" type="file" hidden>
  <input id="disabled" type="file" disabled>
  <input id="text">
</form>
<iframe id="sub" srcdoc="<input type=file>"></iframe>
<div id="component"></div>
<script>
document.getElementById("component").attachShadow({mode:"open"}).innerHTML = "<input type=file>";
window.changes = [];
for (const event of ["input", "change"]) document.querySelector("form").addEventListener(event,
  e => window.changes.push([event, e.target.files.length]));
</script>"""


def rejects(exception, action):
    try:
        action()
    except exception:
        return
    raise AssertionError(f"Expected {exception.__name__}")


def upload(driver, path):
    with BytesIO() as data:
        with ZipFile(data, "w", ZIP_DEFLATED) as archive:
            archive.write(path, path.name)
        return driver.execute(Command.UPLOAD_FILE, {"file": encodebytes(data.getvalue()).decode()})["value"]


def open_form(driver, origin):
    def ready(browser):
        try:
            browser.get(origin + "/files")
        except WebDriverException as error:
            if "ERR_CONNECTION_REFUSED" in error.msg:
                return False
            raise
        return True

    WebDriverWait(driver, 8, poll_frequency=0.2).until(ready)


def verify(driver, origin, hutr):
    open_form(driver, origin)

    def get(name):
        return driver.find_element(By.ID, name)

    def names(element):
        return driver.execute_script("return Array.from(arguments[0].files, f => f.name)", element)

    with TemporaryDirectory() as root:
        note = Path(root) / "Пример №1.txt"
        note.write_bytes("Проверка".encode())
        binary = Path(root) / "content.bin"
        binary.write_bytes(bytes(range(256)) * 4)
        empty = Path(root) / "empty.txt"
        empty.touch()
        single = get("single")
        single.send_keys(str(note))
        assert driver.execute_async_script("""
            const done = arguments[arguments.length - 1];
            const file = new FormData(document.querySelector("form")).get("document");
            file.text().then(text => done([file.name, file.type, text]));
        """) == [note.name, "text/plain", "Проверка"]
        received = driver.execute_async_script("""
            const done = arguments[arguments.length - 1];
            fetch("/file-echo", {method:"POST", body:new FormData(document.querySelector("form"))})
                .then(r => r.text()).then(done, () => done(""));
        """)
        assert f'name="document"; filename="{note.name}"' in received
        assert "Проверка" in received and str(root) not in received
        assert driver.execute_script("return changes") == [["input", 1], ["change", 1]]
        single.send_keys(str(binary))
        assert names(single) == [binary.name]
        assert driver.execute_async_script("""
            const done = arguments[arguments.length - 1];
            arguments[0].files[0].arrayBuffer().then(buffer => done(Array.from(new Uint8Array(buffer))));
        """, single) == list(binary.read_bytes())
        pair = f"{note}\n{empty}"
        rejects(InvalidArgumentException, lambda: single.send_keys(pair))
        assert names(single) == [binary.name]
        single.clear()
        assert names(single) == []
        multiple = get("multiple")
        multiple.send_keys(pair)
        multiple.send_keys(str(binary))
        assert names(multiple) == [note.name, empty.name, binary.name]
        multiple.clear()
        assert names(multiple) == []
        get("hidden").send_keys(str(note))
        assert names(get("hidden")) == [note.name]
        nested = get("component").shadow_root.find_element(By.CSS_SELECTOR, "input")
        nested.send_keys(str(note))
        assert names(nested) == [note.name]
        driver.switch_to.frame(get("sub"))
        try:
            child = driver.find_element(By.TAG_NAME, "input")
            child.send_keys(str(empty))
            assert names(child) == [empty.name]
        finally:
            driver.switch_to.default_content()
        driver.execute_script("arguments[0].remove()", single)
        rejects(StaleElementReferenceException, lambda: single.send_keys(str(note)))
        print("File inputs: UTF-8, form data, binary, change events, multiple, clear, hidden, frame and shadow root passed")
        if not hutr:
            return None
        assert driver.capabilities["strictFileInteractability"] is False
        rejects(ElementNotInteractableException, lambda: get("disabled").send_keys(str(note)))
        rejects(InvalidArgumentException, lambda: get("text").send_keys(str(note)))
        assert get("text").get_attribute("value") == ""
        rejects(InvalidArgumentException, lambda: driver.execute(Command.UPLOAD_FILE, {"file": "bad"}))
        with driver.file_detector_context(UselessFileDetector):
            rejects(InvalidArgumentException, lambda: multiple.send_keys(str(note)))
        assert names(multiple) == []
        handle = upload(driver, note)
        assert str(root) not in handle and note.name not in handle
        with driver.file_detector_context(UselessFileDetector):
            multiple.send_keys(handle)
        assert names(multiple) == [note.name]
        limit = Path(root) / "limit.bin"
        limit.write_bytes(Random(15).randbytes(4 * 1024 * 1024))
        multiple.clear()
        multiple.send_keys(str(limit))
        assert driver.execute_script("return arguments[0].files[0].size", multiple) == limit.stat().st_size
        limit.write_bytes(bytes(4 * 1024 * 1024 + 1))
        rejects(InvalidArgumentException, lambda: multiple.send_keys(str(limit)))
        assert names(multiple) == [limit.name]
        print("Multipart delivery, exact 4 MiB limit and oversized file rejection passed")
        print("Hutr upload: disabled, wrong field, bad archive, host path rejection and session handle passed")
        return handle


def verify_strict(driver, origin, old_handle):
    assert driver.capabilities["strictFileInteractability"] is True
    open_form(driver, origin)
    single = driver.find_element(By.ID, "single")
    with driver.file_detector_context(UselessFileDetector):
        rejects(InvalidArgumentException, lambda: single.send_keys(old_handle))
    with TemporaryDirectory() as root:
        path = Path(root) / "small.txt"
        path.write_text("test", encoding="utf-8")
        hidden = driver.find_element(By.ID, "hidden")
        rejects(ElementNotInteractableException, lambda: hidden.send_keys(str(path)))
        single.send_keys(str(path))
        assert driver.execute_script("return arguments[0].files.length", single) == 1
        driver.execute_script("""
            const input = arguments[0];
            input.blur();
            input.onfocus = () => input.disabled = true;
        """, single)
        rejects(ElementNotInteractableException, lambda: single.send_keys(str(path)))
        assert driver.execute_script("return arguments[0].files.length", single) == 1
    print("Strict file interaction and expired file handle rejection passed")
