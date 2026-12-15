//! Real HTTP models endpoint: no model inference or remote service.
use auto_monitor_core::providers::{model_catalog, DiscoveryOptions, ProviderAvailability};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    thread,
};
#[test]
fn configured_gateway_catalog_replaces_unrelated_cli_cache_and_preserves_custom_model() {
    let root = std::env::temp_dir().join(format!("gateway-models-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    for (status,body) in [(200,json!({"data":[{"id":"gateway-model-b"},{"id":"gateway-model-a","supported_reasoning_efforts":["low","high","invalid","high"],"private":"do not forward"},{"id":"gateway-model-b"},{"id":"bad\nmodel"},{"id":""}]}).to_string()),(401,"unauthorized synthetic-key".into()),(200,"not JSON".into()),(200,"{}".into()),(200,"x".repeat(2*1024*1024+1))] {
  let expected_success=status==200&&body.contains("gateway-model-a");
  let listener=TcpListener::bind("127.0.0.1:0").unwrap();let endpoint=format!("http://{}/v1",listener.local_addr().unwrap());
  let peer=thread::spawn(move||{let(mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();let mut request=Vec::new();let mut buf=[0;1024];while !request.windows(4).any(|w|w==b"\r\n\r\n"){let n=stream.read(&mut buf).unwrap();assert!(n>0);request.extend_from_slice(&buf[..n]);}let request=String::from_utf8(request).unwrap();assert!(request.starts_with("GET /v1/models "));assert!(request.to_ascii_lowercase().contains("authorization: bearer synthetic-key"));write!(stream,"HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).ok();});
  let settings=root.join("agent-settings.json");fs::write(&settings,json!({"agents":{"codex":{"auth_mode":"api_key","api_key":"synthetic-key","endpoint":endpoint,"model":"manual-model"}}}).to_string()).unwrap();
  let options=DiscoveryOptions{settings_path:Some(settings),home_directory:Some(root.clone()),..Default::default()};
  let catalog=model_catalog(&options,&BTreeMap::from([("codex",ProviderAvailability::Available(std::env::current_exe().unwrap()))]),&root);peer.join().unwrap();
  let rows=catalog["models"]["codex"]["models"].as_array().unwrap();let ids:Vec<_>=rows.iter().map(|r|r["id"].as_str().unwrap()).collect();
  if expected_success{assert_eq!(ids,["gateway-model-a","gateway-model-b"]);assert_eq!(rows[0]["supported_reasoning_efforts"],json!(["low","high"]));assert!(rows[0].get("private").is_none());}else{assert!(ids.is_empty());assert!(catalog["models"]["codex"]["note"].is_string());}
  assert!(!catalog.to_string().contains("synthetic-key"));
 }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rotating_keys_replaces_gateway_models_without_paseo_cache_or_saved_id_pollution(){
    let root=std::env::temp_dir().join(format!("gateway-key-rotation-{}",std::process::id()));fs::create_dir_all(root.join(".codex")).unwrap();
    fs::write(root.join(".codex/models_cache.json"),json!({"models":[{"slug":"old-cache-model"}]}).to_string()).unwrap();
    let source=root.join("paseo-peer.rs");fs::write(&source,r#"fn main(){let args:Vec<_>=std::env::args().collect();if args.iter().any(|a|a=="ls"){println!("[{{\"provider\":\"codex\",\"status\":\"available\"}}]");}else{println!("[{{\"id\":\"old-paseo-model\"}}]");}}"#).unwrap();
    let paseo=root.join(format!("paseo-peer{}",std::env::consts::EXE_SUFFIX));assert!(std::process::Command::new("rustc").arg(&source).arg("-o").arg(&paseo).status().unwrap().success());
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();let endpoint=format!("http://{}/v1",listener.local_addr().unwrap());
    let peer=thread::spawn(move||{for key in ["key-before","key-after"]{let(mut stream,_)=listener.accept().unwrap();let mut bytes=Vec::new();let mut buf=[0;1024];while !bytes.windows(4).any(|w|w==b"\r\n\r\n"){let n=stream.read(&mut buf).unwrap();assert!(n>0);bytes.extend_from_slice(&buf[..n]);}let request=String::from_utf8(bytes).unwrap().to_lowercase();assert!(request.contains(&format!("authorization: bearer {key}")));let id=if key=="key-before"{"old-key-model"}else{"new-key-model"};let body=json!({"data":[{"id":id}]}).to_string();write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();}});
    let settings=root.join("agent-settings.json");let options=DiscoveryOptions{settings_path:Some(settings.clone()),home_directory:Some(root.clone()),..Default::default()};
    let available=BTreeMap::from([("codex",ProviderAvailability::Available(std::env::current_exe().unwrap())),("paseo",ProviderAvailability::Available(paseo))]);
    for (key,expected) in [("key-before","old-key-model"),("key-after","new-key-model")]{
        fs::write(&settings,json!({"agents":{"codex":{"auth_mode":"api_key","api_key":key,"endpoint":endpoint,"model":"old-key-model"}}}).to_string()).unwrap();
        let catalog=model_catalog(&options,&available,&root);let rows=catalog["models"]["codex"]["models"].as_array().unwrap();assert_eq!(rows.len(),1,"{catalog}");assert_eq!(rows[0]["id"],expected);assert_eq!(rows[0]["source"],"gateway_api");assert_eq!(catalog["paseo_backends"][0]["models"][0]["id"],"old-paseo-model");
    }
    peer.join().unwrap();fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_unconfigured_catalog_does_not_invent_a_default_model_or_capabilities(){
 let catalog=model_catalog(&DiscoveryOptions::default(),&BTreeMap::new(),&std::env::temp_dir());assert!(catalog.get("default_models").is_none());
}
