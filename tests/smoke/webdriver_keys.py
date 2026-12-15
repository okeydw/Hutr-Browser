from selenium.webdriver.common.action_chains import ActionChains
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.common.exceptions import WebDriverException


FIXTURE = """
document.body.innerHTML='<input id="amount">';
window.events=[];
const field = document.getElementById('amount');
for (const type of ['keydown', 'keyup']) {
    field.addEventListener(type, e => {
        events.push([type, e.key, e.code, e.location, e.keyCode, e.shiftKey, e.repeat]);
        if (e.key.length > 1) e.preventDefault();
    });
}
field.focus();
"""


def verify_mixed_commands(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script("""
        document.body.innerHTML = '<textarea id="entry"></textarea><button id="choose">Выбрать</button>';
        const button = document.getElementById('choose');
        window.clicks = [];
        for (const type of ['mousedown', 'mouseup', 'click']) {
            button.addEventListener(type, e => {
                clicks.push([type, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey]);
            });
        }
        window.up = [];
        document.addEventListener('keyup', e => {
            if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) {
                up.push([e.key, e.shiftKey || e.ctrlKey || e.altKey || e.metaKey]);
            }
        });
    """)
    field = driver.find_element(By.ID, "entry")
    button = driver.find_element(By.ID, "choose")

    def click_with(*modifiers):
        button.click()
        flags = [key in modifiers for key in (Keys.SHIFT, Keys.CONTROL, Keys.ALT, Keys.META)]
        observed = driver.execute_script("return clicks.splice(0)")
        assert observed == [[event, *flags] for event in ("mousedown", "mouseup", "click")], observed

    def expect_text(value):
        actual = field.get_property("value")
        assert actual == value, (actual, value)

    try:
        for shift in (Keys.SHIFT, Keys.RIGHT_SHIFT):
            field.clear()
            ActionChains(driver).key_down(shift).perform()
            click_with(Keys.SHIFT)
            click_with(Keys.SHIFT)
            field.send_keys("a1")
            expect_text("A!")
            field.send_keys("b")
            expect_text("A!b")
            ActionChains(driver).send_keys("c").key_up(shift).perform()
            expect_text("A!bC")
            click_with()
        ActionChains(driver).key_down(Keys.CONTROL).key_down(Keys.SHIFT).perform()
        click_with(Keys.SHIFT, Keys.CONTROL)
        ActionChains(driver).key_up(Keys.SHIFT).perform()
        click_with(Keys.CONTROL)
        field.send_keys("a")
        field.send_keys("replaced")
        expect_text("replaced")
        ActionChains(driver).reset_actions()
        click_with()
        if "hutr:profileId" in driver.capabilities:
            ActionChains(driver).key_down(Keys.SHIFT).perform()
            try:
                field.send_keys("abc\ue02a")
            except WebDriverException as error:
                assert "Клавиша" in str(error), error
            else:
                raise AssertionError("Unknown reserved key was accepted with Shift held")
            expect_text("replaced")
            click_with(Keys.SHIFT)
            ActionChains(driver).reset_actions()
            click_with()
        ActionChains(driver).key_down(Keys.SHIFT).perform()
        field.send_keys(Keys.NULL, "x")
        expect_text("replacedx")
        click_with()
        ActionChains(driver).reset_actions()
        for key in (Keys.ALT, Keys.META):
            ActionChains(driver).key_down(key).perform()
            click_with(key)
            ActionChains(driver).reset_actions()
            click_with()
        field.clear()
        field.send_keys(Keys.ALT, "a", Keys.NULL, Keys.META, "q", Keys.NULL)
        expect_text("aq")
        driver.execute_script("up.length = 0")
        field.send_keys(Keys.SHIFT, Keys.CONTROL, Keys.ALT, Keys.META, Keys.NULL)
        released = driver.execute_script("return up.splice(0)")
        assert released == [[key, False] for key in ("Shift", "Control", "Alt", "Meta")], released
        for direct in (True, False):
            field.clear()
            field.click()
            text = "один\r\nдва\nтри\r!"
            if direct:
                field.send_keys(text)
            else:
                ActionChains(driver).send_keys(text).perform()
            expect_text("один\nдва\nтри!")
    finally:
        ActionChains(driver).reset_actions()
    print("Mixed action chains, element clicks, modifier release and Windows line endings passed")


def verify_keys(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script(FIXTURE)
    field = driver.find_element(By.ID, "amount")

    def read():
        data = driver.execute_script("""
            const field = arguments[0], text = field.value;
            field.value = '';
            return [text, window.events.splice(0)];
        """, field)
        return data

    def check(keys, expected, value="", actions=False):
        if actions:
            ActionChains(driver).send_keys(*keys).perform()
        else:
            field.send_keys(*keys)
        text, events = read()
        assert text == value, (text, value, events)
        actual = [row[:5] for row in events]
        wanted = [[kind, *event] for event in expected for kind in ("keydown", "keyup")]
        assert actual == wanted, (actual, wanted)

    digits = [getattr(Keys, f"NUMPAD{i}") for i in range(10)]
    operators = [Keys.ADD, Keys.SUBTRACT, Keys.MULTIPLY, Keys.DIVIDE, Keys.DECIMAL, Keys.SEPARATOR]
    functions = [getattr(Keys, f"F{i}") for i in range(1, 13)]
    navigation = ["PageUp", "PageDown", "End", "Home", "ArrowLeft", "ArrowUp",
                  "ArrowRight", "ArrowDown", "Insert", "Delete"]
    for actions in (False, True):
        location = 3 if actions else 0
        check(digits + operators,
              [(str(i), f"Numpad{i}", location, 96+i) for i in range(10)] + [
                  ("+", "NumpadAdd", location, 107), ("-", "NumpadSubtract", location, 109),
                  ("*", "NumpadMultiply", location, 106), ("/", "NumpadDivide", location, 111),
                  (".", "NumpadDecimal", location, 110), (",", "NumpadComma" if actions else "Comma", location, 188)
              ], "0123456789+-*/.,", actions)
        check(functions, [(f"F{i}", f"F{i}", 0, 111+i) for i in range(1, 13)], actions=actions)
        check([Keys.CANCEL, Keys.HELP, Keys.CLEAR, Keys.PAUSE, Keys.ZENKAKU_HANKAKU, Keys.RETURN, Keys.ENTER],
              [("Cancel", "" if actions else "Abort", 0, 3), ("Help", "Help", 0, 47),
               ("Clear", "" if actions else "NumpadClear", 0, 12), ("Pause", "Pause", 0, 19),
               ("ZenkakuHankaku", "" if actions else "Lang5", 0, 244), ("Enter", "Enter", 0, 13),
               ("Enter", "NumpadEnter", 1, 13) if actions else ("Enter", "Enter", 0, 13)], actions=actions)
        codes = [f"Numpad{i}" for i in "931748620"] + ["NumpadDecimal"] if actions else navigation
        check([chr(0xe054+i) for i in range(10)],
              list(zip(navigation, codes, [location]*10, [*range(33, 41), 45, 46])), actions=actions)
        if actions:
            ActionChains(driver).send_keys("A!b").perform()
        else:
            field.send_keys("A!b")
        text, events = read()
        assert text == "A!b"
        assert [(e[1], e[5]) for e in events if e[0] == "keydown" and e[1] != "Shift"] == [
            ("A", True), ("!", True), ("b", False)
        ], events
        assert sum(e[1] == "Shift" for e in events) == (0 if actions else 4), events

    check([Keys.RIGHT_SHIFT, Keys.RIGHT_CONTROL, Keys.RIGHT_ALT, Keys.RIGHT_META],
          [("Shift", "ShiftRight", 2, 161), ("Control", "ControlRight", 2, 163),
           ("Alt", "AltRight", 2, 165), ("Meta", "MetaRight", 2, 92)], actions=True)
    field.send_keys(Keys.RIGHT_SHIFT, "x", Keys.NULL, "y")
    text, events = read()
    assert text == "Xy" and events[0][2] == "ShiftLeft" and not events[-1][5], (text, events)
    ActionChains(driver).key_down(Keys.RIGHT_SHIFT).send_keys("a").perform()
    ActionChains(driver).reset_actions()
    ActionChains(driver).send_keys("b").perform()
    text, events = read()
    assert text == "Ab" and events[-1][5] is False, (text, events)
    if "hutr:profileId" in driver.capabilities:
        for send in (lambda: field.send_keys("abc\ue02a"), lambda: ActionChains(driver).send_keys("abc\ue02a").perform()):
            try:
                send()
            except WebDriverException as error:
                assert "Клавиша" in str(error), error
            else:
                raise AssertionError("Unknown reserved key was accepted")
            assert read() == ["", []]
        check([Keys.NUMPAD1], [("1", "Numpad1", 3, 97)], "1", True)
    print("Function keys, keypad, keyboard locations, right modifiers, reset and shifted text passed")
    verify_mixed_commands(driver, origin)
