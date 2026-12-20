use std::{io::{Read, Write}, net::TcpListener};
use serde_json::{Value, json};

fn listen() -> (TcpListener,String) {
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let address=format!("http://{}",listener.local_addr().unwrap());
    (listener,address)
}

fn write_http(socket:&mut std::net::TcpStream,status:&str,body:&Value) {
    let text=body.to_string();
    write!(socket,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",text.len()).unwrap();
}

fn read_case(failure: &str) -> crate::github_ui::GithubRead {
    let foreign=failure=="foreign";
    let pull=failure=="pull";
    let (listener,base)=listen();
    let worker=std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut socket,_) = listener.accept().unwrap();
            let mut buffer=[0u8;4096];
            let length=socket.read(&mut buffer).unwrap();
            let line=String::from_utf8_lossy(&buffer[..length]).lines().next().unwrap_or("").to_string();
            if line.starts_with("GET /api/workspaces/ws/github/checks ") {
                if foreign {
                    write_http(&mut socket,"409 Conflict",&json!({"code":"no_github_remote","message":"Pull requests and checks need a GitHub remote; this project's is gitlab.com/example/repo."}));
                } else {
                    write_http(&mut socket,"200 OK",&json!({"checks":[{"name":"early","state":"pass"},{"name":"later","state":"fail","link":"https://github.com/example/repo/actions/runs/1"}]}));
                }
            } else if line.starts_with("GET /api/workspaces/ws/github/pr ") {
                if pull {
                    write_http(&mut socket,"409 Conflict",&json!({"code":"server_error","error":"Could not read this pull request"}));
                } else {
                    write_http(&mut socket,"200 OK",&json!({"pr":null}));
                }
            } else if line.starts_with("GET /api/workspaces/ws/github ") {
                write_http(&mut socket,"200 OK",&json!({"available":true,"branch":"rust","upstream":"origin/rust","ahead":2,"remoteBehind":0,"remoteUrl":"git@gitlab.com:example/repo.git"}));
            } else {
                write_http(&mut socket,"404 Not Found",&json!({"code":"unexpected","message":line}));
            }
        }
    });
    let client=awui_client::Client::new(base).unwrap();
    let read=crate::github_ui::read(&client,"ws",Some("chat")).unwrap();
    worker.join().unwrap();
    read
}

#[test]
fn a_foreign_remote_is_not_an_error_and_keeps_ordinary_push_available() {
    let read=read_case("foreign");
    assert!(read.foreign_remote && !read.read_error);
    assert!(read.note.is_none(),"a supported non-GitHub refusal is informational only");
    assert!(read.view.can_push,"the local git line keeps its branch push action");
    assert!(!read.view.can_create_pr,"the non-GitHub remote never opens an ordinary GitHub PR form");
    assert!(read.watch.is_none() && read.stack.is_none());
    assert!(read.view.pr.is_none());
}

#[test]
fn a_failed_pr_read_keeps_successful_checks_and_never_invents_fresh_permission() {
    let read=read_case("pull");
    assert!(!read.foreign_remote && read.read_error);
    assert_eq!(read.note.as_deref(),Some("HTTP 409: server_error: Could not read this pull request"));
    assert!(!read.view.can_create_pr);
    assert!(read.view.can_push);
    assert!(read.view.pr.is_none());
    assert_eq!(read.view.checks.iter().map(|check|check.name.as_str()).collect::<Vec<_>>(),["early","later"],"successful check rows retain GitHub's order");
    assert!(read.watch.is_none() && read.stack.is_none());
}

#[test]
fn unavailable_git_status_keeps_its_honest_capability_disablement() {
    let status:awui_api::GithubStatus=serde_json::from_value(json!({"available":false,"branch":"rust","reason":"GitHub CLI is not installed"})).unwrap();
    let read=crate::github_ui::GithubRead { view:awui_view::github::GithubView::from_responses(&status,None,&[],false),watch:None,stack:None,note:None,foreign_remote:false,read_error:false,status };
    assert!(!read.view.can_push && !read.view.can_create_pr);
    assert_eq!(read.view.refusal.as_deref(),Some("GitHub CLI is not installed"));
}
