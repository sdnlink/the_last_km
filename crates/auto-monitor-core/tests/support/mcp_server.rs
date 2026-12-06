// A standalone std-only MCP peer, compiled by the integration test (never shipped).
use std::{env,fs,io::{self,BufRead,Write},time::Duration};
fn main(){
    let mode=env::args().nth(1).unwrap_or_default();
    for input in io::stdin().lock().lines(){
        let input=input.unwrap();
        if mode=="stall" {std::thread::sleep(Duration::from_secs(30));continue;}
        if mode=="invalid" {println!("unexpected server diagnostic");continue;}
        let Some(tail)=input.split("\"id\":").nth(1) else {continue};
        let id=tail.split([',','}']).next().unwrap().parse::<u64>().unwrap();
        if !input.contains("\"method\":") {continue;}
        let result=if input.contains("\"method\":\"initialize\"") {
            "{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"controlled-model\",\"version\":\"1\"}}".to_owned()
        }else if input.contains("\"method\":\"tools/list\"") {
            if !input.contains("\"cursor\":") {"{\"tools\":[],\"nextCursor\":\"second\"}".into()}
            else {"{\"tools\":[{\"name\":\"model\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"prompt\":{\"type\":\"string\"}},\"required\":[\"prompt\"]},\"annotations\":{\"readOnlyHint\":true}}]}".into()}
        }else if input.contains("\"method\":\"tools/call\"") {
            if let Ok(trace)=env::var("MCP_TRACE") {fs::write(trace,&input).unwrap();}
            if mode=="role" {
                let context=std::path::PathBuf::from(env::var_os("AUTO_MONITOR_CONTEXT_FILE").unwrap());
                let root=context.parent().unwrap().to_path_buf();let report=root.join("controlled-report.json");
                let output=std::process::Command::new(env::var_os("MCP_ROLE_TEST").unwrap())
                    .args(["--ignored","--exact","role_child","--nocapture","--quiet","--"])
                    .arg(&context).arg(&report).output().unwrap();
                assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
                format!("{{\"content\":[],\"structuredContent\":{}}}",fs::read_to_string(&report).unwrap())
            } else if mode=="tool-error" {"{\"isError\":true,\"content\":[{\"type\":\"text\",\"text\":\"model unavailable\"}]}".into()}
            else {"{\"content\":[{\"type\":\"text\",\"text\":\"{\\\"answer\\\":\\\"模型已调用\\\"}\"}],\"isError\":false}".into()}
        }else {continue};
        let id=if mode=="badid" {id+100}else{id};
        let response=format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}\n");
        // Fragment JSON and UTF-8 bytes across writes.
        let middle=response.len()/2;
        let mut stdout=io::stdout().lock();stdout.write_all(&response.as_bytes()[..middle]).unwrap();stdout.flush().unwrap();
        stdout.write_all(&response.as_bytes()[middle..]).unwrap();stdout.flush().unwrap();
    }
}
