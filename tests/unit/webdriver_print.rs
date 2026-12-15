use super::*;

#[test]
fn print_settings_convert_centimeters_and_filter_fields() {
    let defaults = parameters(json!({})).unwrap();
    assert_eq!(defaults["paperWidth"], 8.5);
    assert_eq!(defaults["paperHeight"], 11.);
    assert_eq!(defaults["marginTop"], 1. / CM);
    assert_eq!(defaults["preferCSSPageSize"], false);
    assert_eq!(defaults["pageRanges"], "");
    let custom = parameters(json!({
        "page":{"width":12.7}, "margin":{"right":2.54},
        "background":true, "orientation":"landscape", "scale":0.1, "shrinkToFit":false,
        "pageRanges":[1, "2, 4 - 6", "-3", "7-"], "headerTemplate":"ignored",
        "transferMode":"ReturnAsBase64"
    }))
    .unwrap();
    assert_eq!(custom["paperWidth"], 5.);
    assert_eq!(custom["paperHeight"], 11.);
    assert_eq!(custom["marginRight"], 1.);
    assert_eq!(custom["marginLeft"], 1. / CM);
    assert_eq!(custom["pageRanges"], "1,2,4-6,1-3,7-");
    for key in ["landscape", "preferCSSPageSize", "printBackground"] {
        assert_eq!(custom[key], true);
    }
    assert!(custom.get("headerTemplate").is_none());
    assert_eq!(custom["transferMode"], "ReturnAsStream");
}

#[test]
fn invalid_options_return_webdriver_errors() {
    for value in [
        json!([]),
        json!({"page":[]}),
        json!({"margin":null}),
        json!({"margin":{"left":-1}}),
        json!({"page":{"height":2}}),
        json!({"orientation":"landscape","margin":{"top":22}}),
        json!({"scale":2.1}),
        json!({"scale":"1"}),
        json!({"orientation":"diagonal"}),
        json!({"background":1}),
        json!({"shrinkToFit":null}),
        json!({"pageRanges":[1.1]}),
        json!({"pageRanges":[0]}),
        json!({"pageRanges":["2-1"]}),
        json!({"pageRanges":["1-2-3"]}),
        json!({"pageRanges":["1,"]}),
        json!({"pageRanges":"2"}),
    ] {
        let err = parameters(value).unwrap_err();
        assert_eq!(
            err.downcast_ref::<DriverError>().unwrap().code,
            "invalid argument"
        );
    }
}

#[tokio::test]
async fn pdf_chunks_are_reassembled_and_stream_closed_even_on_error() {
    for fail in [false, true] {
        let (cdp, mut rx) = Cdp::channel();
        let reader = async {
            let stream = PdfStream {
                cdp: &cdp,
                session: "test",
                handle: "file",
            };
            stream.read().await
        };
        let writer = async {
            for data in [
                json!({"data":STANDARD.encode(b"%PDF-1."),"base64Encoded":true}),
                if fail {
                    json!({"data":"","eof":false})
                } else {
                    json!({"data":"7\n%%EOF","eof":true})
                },
            ] {
                let frame = rx.recv().await.unwrap();
                let request: Value =
                    serde_json::from_slice(frame.strip_suffix(&[0]).unwrap()).unwrap();
                assert_eq!(request["sessionId"], "test");
                assert_eq!(request["method"], "IO.read");
                assert_eq!(request["params"]["handle"], "file");
                cdp.receive(json!({"id":request["id"],"result":data}));
            }
        };
        let (result, ()) = tokio::join!(reader, writer);
        if fail {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), STANDARD.encode(b"%PDF-1.7\n%%EOF"));
        }
        let close = rx.try_recv().unwrap();
        let message: Value = serde_json::from_slice(close.strip_suffix(&[0]).unwrap()).unwrap();
        assert_eq!(message["method"], "IO.close");
        assert_eq!(message["params"]["handle"], "file");
        assert_eq!(message["sessionId"], "test");
    }
}
