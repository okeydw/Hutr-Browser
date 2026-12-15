from selenium.common.exceptions import (
    ElementNotInteractableException,
    NoAlertPresentException,
    UnexpectedAlertPresentException,
)
from selenium.webdriver.common.by import By
from selenium.webdriver.support import expected_conditions as conditions
from selenium.webdriver.support.ui import WebDriverWait


PAGES = {
    "/dialogs": """<!doctype html><meta charset="utf-8"><title>Messages</title>
        <button id="notice" onclick="alert('Готово'); displayed++">Notice</button>
        <button id="confirm" onclick="answer=confirm('Continue?')">Confirm</button>
        <button id="prompt" onclick="answer=prompt('Имя', 'гость')">Prompt</button>
        <button id="pair" onclick="alert('One'); answer=confirm('Two')">Two</button>
        <iframe src="/dialog-frame" id="child"></iframe>
        <script>let displayed=0; let answer;</script>""",
    "/dialog-frame": """<button onclick="this.textContent=prompt('Inside')">Edit</button>""",
}


def waiting(driver):
    return WebDriverWait(driver, 4, poll_frequency=0.05).until(conditions.alert_is_present())


def absent(driver):
    try:
        driver.switch_to.alert
    except NoAlertPresentException:
        return
    raise AssertionError("Unexpected alert")


def verify_dialogs(driver, origin):
    driver.get(origin + "/dialogs")
    absent(driver)
    click = lambda name: driver.find_element(By.ID, name).click()
    click("notice")
    alert = waiting(driver)
    assert alert.text == "Готово", alert.text
    try:
        alert.send_keys("invalid")
    except ElementNotInteractableException:
        pass
    else:
        raise AssertionError("A plain alert accepted text")
    alert.accept()
    absent(driver)
    assert driver.execute_script("return displayed") == 1
    for accept in [True, False]:
        click("confirm")
        alert = waiting(driver)
        assert alert.text == "Continue?"
        alert.accept() if accept else alert.dismiss()
        assert driver.execute_script("return answer") is accept
    for value, accept, expected in [(None, True, "гость"), ("Ёж 🦔", True, "Ёж 🦔"), ("discard", False, None)]:
        click("prompt")
        alert = waiting(driver)
        assert alert.text == "Имя"
        if value is not None:
            alert.send_keys(value)
        alert.accept() if accept else alert.dismiss()
        assert driver.execute_script("return answer") == expected
    click("pair")
    alert = waiting(driver)
    assert alert.text == "One"
    alert.accept()
    alert = waiting(driver)
    assert alert.text == "Two"
    alert.dismiss()
    assert driver.execute_script("return answer") is False
    driver.switch_to.frame(driver.find_element(By.ID, "child"))
    button = driver.find_element(By.TAG_NAME, "button")
    button.click()
    alert = waiting(driver)
    assert alert.text == "Inside"
    alert.send_keys("frame reply")
    alert.accept()
    assert button.text == "frame reply"
    driver.switch_to.default_content()
    driver.execute_script("alert('From script'); displayed++")
    alert = waiting(driver)
    assert alert.text == "From script"
    alert.dismiss()
    assert driver.execute_script("return displayed") == 2
    original = driver.current_window_handle
    driver.switch_to.new_window("tab")
    try:
        driver.get(origin + "/dialogs")
        click("confirm")
        assert waiting(driver).text == "Continue?"
        driver.switch_to.alert.dismiss()
        assert driver.execute_script("return answer") is False
    finally:
        driver.close()
        driver.switch_to.window(original)
    absent(driver)
    print("Alert, confirm, prompt, consecutive dialogs, scripts, frames and new tabs passed")


def verify_behavior(driver, origin, behavior):
    assert driver.capabilities["unhandledPromptBehavior"] == behavior
    driver.get(origin + "/dialogs")
    driver.find_element(By.ID, "confirm").click()
    assert waiting(driver).text == "Continue?"
    if behavior in ["accept", "dismiss"]:
        assert driver.title == "Messages"
    else:
        try:
            _ = driver.title
        except UnexpectedAlertPresentException as error:
            assert error.alert_text == "Continue?", error.alert_text
        else:
            raise AssertionError(f"Missing unexpected alert error for {behavior}")
    if behavior == "ignore":
        assert driver.switch_to.alert.text == "Continue?"
        driver.switch_to.alert.dismiss()
    absent(driver)
    assert driver.execute_script("return answer") is behavior.startswith("accept")
    print(f"Verified unhandledPromptBehavior={behavior}")
