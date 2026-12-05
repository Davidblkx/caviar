//! Caviar operational web dashboard built with Dioxus.

use caviar_protocol::JobStatus;
use dioxus::prelude::*;

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let default_status = JobStatus::Pending;
    rsx! {
        main {
            h1 { "Caviar" }
            p { "Personal assistant operational dashboard (Milestone 0 skeleton)." }
            p { "Default job state: {default_status:?}" }
        }
    }
}
