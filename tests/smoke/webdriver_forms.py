from selenium.common.exceptions import InvalidElementStateException, StaleElementReferenceException
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import Select


FORM = """
<form id="settings">
  <select id="language" name="language">
    <option value="ru">Русский</option>
    <option value="en">English</option>
    <option disabled id="de" value="de">Deutsch</option>
    <optgroup disabled label="Другие"><option id="fr" value="fr">Français</option></optgroup>
  </select>
  <select id="tags" name="tags" multiple>
    <option id="alpha" value="alpha">Alpha</option>
    <optgroup label="Бета">
      <option id="beta" selected value="beta">Бета</option>
      <option id="gamma" value="gamma">Gamma</option>
    </optgroup>
    <option disabled id="locked">Disabled</option>
  </select>
  <select id="replace"><option>1</option><option id="old">2</option></select>
  <input id="line" value="Пример">
  <textarea id="notes">Line one
Line two</textarea>
  <input id="number" type="number" value="42">
  <input id="date" type="date" value="2026-04-04">
  <input id="color" type="color" value="#002244">
  <input id="lockedText" readonly value="Keep">
  <input id="off" disabled value="Keep">
  <div id="rich" contenteditable><b>Text</b> with <em>format</em></div>
</form>
"""

WATCH = """
const form = arguments[0];
window.formLog = [];
for (const name of ['input', 'change', 'click']) {
    form.addEventListener(name, e => {
        const el = e.target;
        const value = el.selectedOptions ?
            Array.from(el.selectedOptions, opt => opt.value).join(',') : el.value;
        formLog.push([e.type, el.id, value]);
    });
}
form.querySelector('#replace').onchange = e => {
    const next = e.target.cloneNode(true);
    next.value = e.target.value;
    e.target.replaceWith(next);
};
"""


def expect(error, action):
    try:
        action()
    except error:
        return
    raise AssertionError(f"Expected {error.__name__}")


def verify_lists(driver, root):
    def item(name):
        return root.find_element(By.ID, name)

    def check(*expected):
        seen = driver.execute_script("return window.formLog.splice(0)")
        assert seen == list(expected), (seen, expected)

    form = item("settings")
    driver.execute_script(WATCH, form)
    languages = Select(item("language"))
    languages.select_by_value("en")
    check(["change", "language", "en"], ["click", "language", "en"])
    languages.first_selected_option.click()
    check(["click", "language", "en"])
    for name in ("de", "fr", "locked"):
        option = item(name)
        assert not option.is_enabled()
        option.click()
        check()
        assert not option.is_selected()
    tags = Select(item("tags"))
    tags.select_by_visible_text("Alpha")
    check(["change", "tags", "alpha,beta"], ["click", "alpha", "alpha"])
    tags.select_by_index(2)
    check(["change", "tags", "alpha,beta,gamma"], ["click", "gamma", "gamma"])
    tags.deselect_by_visible_text("Бета")
    check(["change", "tags", "alpha,gamma"], ["click", "beta", "beta"])
    assert [option.text for option in tags.all_selected_options] == ["Alpha", "Gamma"]
    assert driver.execute_script("return new FormData(arguments[0]).getAll('tags')", form) == ["alpha", "gamma"]
    tags.deselect_all()
    check(["change", "tags", "gamma"], ["click", "alpha", "alpha"],
          ["change", "tags", ""], ["click", "gamma", "gamma"])
    assert not tags.all_selected_options
    old = item("old")
    old.click()
    check(["change", "replace", "2"])
    expect(StaleElementReferenceException, old.is_selected)
    assert item("replace").get_property("value") == "2"


def verify_long_lists(driver):
    for multiple in (True, False):
        box = driver.execute_script("""
            document.body.innerHTML = '<select size="3"></select>';
            const box = document.querySelector('select');
            box.multiple = arguments[0];
            for (let i = 0; i < 80; i++) box.add(new Option('Option ' + i, String(i)));
            window.mouseLog = [];
            for (const name of ['mouseover', 'mousemove', 'mousedown', 'change', 'mouseup', 'click']) {
                box.addEventListener(name, e => mouseLog.push([name, e.target.localName]));
            }
            return box;
        """, multiple)
        Select(box).select_by_value("60")
        events = driver.execute_script("return mouseLog")
        receiver = "option" if multiple else "select"
        expected = [["mouseover", receiver], ["mousemove", receiver]] if multiple else []
        expected.extend([["change", "select"], ["mouseup", receiver], ["click", receiver]])
        assert events == expected, events
        assert driver.execute_script("""
            const box = arguments[0], row = box.options[60].getBoundingClientRect();
            const area = box.getBoundingClientRect();
            return box.value === '60' && row.top >= area.top && row.bottom <= area.bottom;
        """, box)


def verify_fields(driver):
    for name in ("line", "notes", "number", "date", "rich"):
        field = driver.find_element(By.ID, name)
        field.clear()
        attr = "innerHTML" if name == "rich" else "value"
        assert field.get_property(attr) == ""
        events = driver.execute_script("return formLog.splice(0)")
        assert events == ([] if name == "rich" else [["change", name, ""]]), (name, events)
        field.clear()
        assert driver.execute_script("return formLog.splice(0)") == []
    for name in ("off", "lockedText"):
        field = driver.find_element(By.ID, name)
        expect(InvalidElementStateException, field.clear)
        assert field.get_property("value") == "Keep"
    color = driver.find_element(By.ID, "color")
    for value, expected in [("#1256ab", "#1256ab"), ("red", "#ff0000"), ("rgb(0,255,255)", "#00ffff")]:
        color.send_keys(value)
        assert color.get_property("value") == expected, (value, color.get_property("value"))
    assert driver.execute_script("return formLog.splice(0)") == []
    color.clear()
    assert color.get_property("value") == "#000000"
    assert driver.execute_script("return formLog.splice(0)") == [["change", "color", "#000000"]]


def verify_focus_changes(driver, origin):
    driver.get(origin + "/tab")
    for action in ("clear", "send_keys"):
        for transition in ("readonly", "disabled"):
            field = driver.execute_script("""
                document.body.innerHTML = '<input value="Keep"><input id="next">';
                const field = document.querySelector('input');
                field.addEventListener('focus', () => field.setAttribute(arguments[0], ''), {once:true});
                return field;
            """, transition)
            perform = field.clear if action == "clear" else lambda: field.send_keys("skip")
            expect(InvalidElementStateException, perform)
            assert field.get_property("value") == "Keep"
            assert driver.find_element(By.ID, "next").get_property("value") == ""
    print("Forms: readonly and disabled transitions during focus preserved the original value")


def verify_forms(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script("document.body.innerHTML = arguments[0]", FORM)
    verify_lists(driver, driver)
    verify_fields(driver)
    verify_long_lists(driver)
    frame = driver.execute_script("""
        document.body.innerHTML = '<iframe style="width: 480px; height: 300px"></iframe>';
        const frame = document.querySelector("iframe");
        frame.contentDocument.body.innerHTML = arguments[0];
        return frame;
    """, FORM)
    driver.switch_to.frame(frame)
    try:
        verify_lists(driver, driver)
    finally:
        driver.switch_to.default_content()
    host = driver.execute_script("""
        document.body.innerHTML = '<div id="host"></div>';
        const host = document.querySelector('#host');
        host.attachShadow({mode:'open'}).innerHTML = arguments[0];
        return host;
    """, FORM)
    verify_lists(driver, host.shadow_root)
    print("Forms: single and multiple selects, events, disabled options, rerender, clear, color, frame and Shadow DOM passed")
