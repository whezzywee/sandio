use gpui::{prelude::*, *};

fn path(name: &str) -> &'static str {
    match name {
        "qr" => {
            "M4 4H10V10H4ZM14 4H20V10H14ZM4 14H10V20H4ZM14 14H16M20 14V17M14 17V20H17M20 20h.01M7 7h.01M17 7h.01M7 17h.01"
        }
        "eye" => {
            "M2.5 12Q7 5.5 12 5.5T21.5 12Q17 18.5 12 18.5T2.5 12ZM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z"
        }
        "search" => "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13ZM15.5 15.5 20.5 20.5",
        "vault" => {
            "M5 4H19Q21 4 21 6V17Q21 19 19 19H5Q3 19 3 17V6Q3 4 5 4ZM12 14.5a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 8.5V6.5M12 14.5V16.5M9 11.5H7M15 11.5H17M6 19V21M18 19V21"
        }
        "grid" => "M4 4H10V10H4ZM14 4H20V10H14ZM4 14H10V20H4ZM14 14H20V20H14Z",
        "list" => "M8 6H20M8 12H20M8 18H20M4 6h.01M4 12h.01M4 18h.01",
        "move" => "M12 3V21M3 12H21M9 6 12 3 15 6M9 18 12 21 15 18M6 9 3 12 6 15M18 9 21 12 18 15",
        "more" => "M5 12h.01M12 12h.01M19 12h.01",
        "size" => "M4 20 9 7 14 20M5.8 16H12.2M15 20 18 12 21 20M16 17.5H20",
        "mobile" => "M8 3H16Q18 3 18 5V19Q18 21 16 21H8Q6 21 6 19V5Q6 3 8 3ZM11 18H13",
        "phone" => {
            "M5 3H8L10 8L7.5 10Q9.5 14.5 14 16.5L16 14L21 16V19Q21 21 18 21Q5 19 3 6Q3 3 5 3Z"
        }
        "spin" => "M12 3.5a8.5 8.5 0 0 1 8.5 8.5",
        "trash" => "M4 7H20M9 7V4.5H15V7M6.5 7 7.5 20H16.5L17.5 7M10 11V16M14 11V16",
        "pencil" => "M4 20 5 15.5 16 4.5 19.5 8 8.5 19ZM13.5 7 17 10.5",
        "down" => "M12 5V18.5M6.5 13 12 18.5 17.5 13",
        "left" => "M14.5 6 8.5 12 14.5 18",
        "image" => {
            "M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4ZM3.5 17 9 11.5 13.5 16 16.5 13 21 17.5M15.5 9h.01"
        }
        "hash" => "M10 3 7 21M17 3l-3 18M4 8.5H21M3 15.5H20",
        "chat" => "M4 5H20Q21 5 21 6V16Q21 17 20 17H9L4 21V6Q4 5 5 5Z",
        "folder" => "M3 7Q3 5 5 5H9.5L12 7.5H19Q21 7.5 21 9.5V18Q21 20 19 20H5Q3 20 3 18Z",
        "file" => "M6 3H14L19 8V20Q19 21 18 21H6Q5 21 5 20V4Q5 3 6 3ZM14 3V8H19",
        "silent" => "M4 9.5H7.5L12 5.5V18.5L7.5 14.5H4ZM16 9L22 15M22 9L16 15",
        "stop" => "M6 5H18Q19 5 19 6V18Q19 19 18 19H6Q5 19 5 18V6Q5 5 6 5Z",
        "voice" => {
            "M4 9.5H7.5L12 5.5V18.5L7.5 14.5H4ZM15.5 9Q17 12 15.5 15M18.5 6.5Q22 12 18.5 17.5"
        }
        "headphones" => {
            "M4 15V12a8 8 0 0 1 16 0V15M4 14H7.5V20H6Q4 20 4 18ZM20 14H16.5V20H18Q20 20 20 18Z"
        }
        "deaf" => {
            "M4 15V12a8 8 0 0 1 13.7-5.6M20 12V15M4 14H7.5V20H6Q4 20 4 18ZM20 14H16.5V20H18Q20 20 20 18ZM3 3 21 21"
        }
        "mic" => "M9 6a3 3 0 0 1 6 0V12a3 3 0 0 1-6 0ZM5.5 11.5a6.5 6.5 0 0 0 13 0M12 18V21.5",
        "mute" => "M9 6a3 3 0 0 1 6 0V10M5.5 11.5a6.5 6.5 0 0 0 11 4.7M12 18V21.5M3 3 21 21",
        "screen" => {
            "M4 4.5H20Q21.5 4.5 21.5 6V15.5Q21.5 17 20 17H4Q2.5 17 2.5 15.5V6Q2.5 4.5 4 4.5ZM8.5 20.5H15.5M12 17V20.5"
        }
        "live" => {
            "M12 12h.01M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7M5.5 5.5a9.2 9.2 0 0 0 0 13M18.5 5.5a9.2 9.2 0 0 1 0 13"
        }
        "send" => "M4 12 20 4 16.5 20 11.5 13.5ZM11.5 13.5 20 4",
        "plus" => "M12 5V19M5 12H19",
        "attach" => {
            "M18.5 11 11 18.5a4.9 4.9 0 0 1-7-7L12 3.6a3.3 3.3 0 0 1 4.6 4.6L8.8 16a1.6 1.6 0 0 1-2.3-2.3L13.5 6.7"
        }
        "close" => "M6.5 6.5 17.5 17.5M17.5 6.5 6.5 17.5",
        "check" => "M5 12.5 10 17.5 19 7",
        "max" => "M6 6H18V18H6Z",
        "pop" => "M8 18H4Q2 18 2 16V6Q2 4 4 4H19Q21 4 21 6V8M11 11H22V20H11Z",
        "motion" => "M2 7H8M2 12H6M2 17H8M10 4L21 12L10 20Z",
        "detail" => "M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15M9 12H15M12 9V15",
        "min" => "M6 12H18",
        "users" => {
            "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7ZM2.5 20Q3 14.5 9 14.5T15.5 20M16 4.3a3.5 3.5 0 0 1 0 6.4M18 14.8Q21 15.8 21.5 20"
        }
        "invite" => {
            "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7ZM2.5 20Q3 14.5 9 14.5T15.5 20M19 8V14M16 11H22"
        }
        "gear" => {
            "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 2.5V5M12 19V21.5M2.5 12H5M19 12H21.5M5.3 5.3 7 7M17 17l1.7 1.7M5.3 18.7 7 17M17 7l1.7-1.7"
        }
        "help" => {
            "M21 12A9 9 0 1 1 3 12a9 9 0 0 1 18 0ZM9.5 9.5a2.6 2.6 0 1 1 3.6 2.4c-.7.3-1.1.9-1.1 1.6v.5M12 17h.01"
        }
        "wifi" => {
            "M2.5 8.5Q12 0 21.5 8.5M5.5 12Q12 6.5 18.5 12M8.7 15.3Q12 12.6 15.3 15.3M12 19h.01"
        }
        "copy" => {
            "M9 9H19Q20 9 20 10V20Q20 21 19 21H9Q8 21 8 20V10Q8 9 9 9ZM5 15H4.5Q4 15 4 14.5V4.5Q4 4 4.5 4H14.5Q15 4 15 4.5V5"
        }
        "hangup" => {
            "M3 14.5Q3 10 12 10T21 14.5L20.5 16.5Q20.2 17.5 19 17.2L15.8 16.4Q15 16.2 15 15.3V13.5Q12 12.5 9 13.5V15.3Q9 16.2 8.2 16.4L5 17.2Q3.8 17.5 3.5 16.5Z"
        }
        "signal" => "M5 19V16M9.5 19V12.5M14 19V9M18.5 19V5",
        "expand" => "M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15",
        "shrink" => "M9 4V9H4M20 9H15V4M15 20V15H20M4 15H9V20",
        "chevron" => "M6 9.5 12 15.5 18 9.5",
        "right" => "M9.5 6 15.5 12 9.5 18",
        "pause" => "M8.5 5V19M15.5 5V19",
        "play" => "M7 4L20 12L7 20Z",
        "download" => "M12 4V15M7 10.5 12 15.5 17 10.5M5 20H19",
        "lock" => {
            "M6.5 10.5H17.5Q19 10.5 19 12V19Q19 20.5 17.5 20.5H6.5Q5 20.5 5 19V12Q5 10.5 6.5 10.5ZM8 10.5V7.5a4 4 0 0 1 8 0V10.5"
        }
        "leave" => "M14 4H18Q19.5 4 19.5 5.5V18.5Q19.5 20 18 20H14M10 16.5 5.5 12 10 7.5M5.5 12H15",
        "mouse" => "M12 3Q18 3 18 10V14Q18 21 12 21T6 14V10Q6 3 12 3ZM12 3V9",
        "home" => "M3.5 11 12 4 20.5 11M6 9V19.5H18V9",
        "radar" => "M12 12h.01M12 3a9 9 0 1 0 9 9M12 7.5a4.5 4.5 0 1 0 4.5 4.5",
        _ => "M6 12H18",
    }
}

pub fn icon(name: &str, n: f32, color: u32) -> Svg {
    let s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{}" fill="none" stroke="black" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round"/></svg>"#,
        path(name)
    );
    svg()
        .data(s.as_bytes())
        .size(px(n))
        .text_color(rgb(color))
        .flex_none()
}

const ARROW: &str = "M3 2 3 17.5 7.2 13.6 9.9 19.8 12.6 18.6 9.9 12.5 15.6 12.5Z";

/// A two-tone pointer for the remote cursor: dark outline under a light fill.
pub fn pointer(n: f32) -> Div {
    let layer = |stroke: f32, color: u32| {
        let s = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{ARROW}" fill="black" stroke="black" stroke-width="{stroke}" stroke-linejoin="round"/></svg>"#
        );
        svg()
            .data(s.as_bytes())
            .size(px(n))
            .absolute()
            .top_0()
            .left_0()
            .text_color(rgb(color))
    };
    div()
        .size(px(n))
        .relative()
        .child(layer(2.6, 0x101218))
        .child(layer(0.01, 0xffffff))
}
