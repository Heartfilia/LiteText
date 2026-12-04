//! Fail-closed orphan inspection and reversible quarantine. No age-based GC.
use std::{collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}};
use fs2::FileExt;

#[derive(Clone,Debug)]
pub(crate) struct Candidate {pub relative:PathBuf,pub bytes:u64}
fn no_links(path:&Path)->Result<(),String>{
    let mut at=Some(path);
    while let Some(p)=at {
        match fs::symlink_metadata(p){
            Ok(m) if m.file_type().is_symlink()=>return Err(format!("Symlink boundary; retained: {}",p.display())),
            Ok(_)=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.to_string()),
        }
        at=p.parent();
    } Ok(())
}
fn app_root()->Result<PathBuf,String>{eframe::storage_dir("LiteText").ok_or_else(||"Application storage unavailable".into())}
fn sidecar(path:&Path)->PathBuf{
    let mut name=std::ffi::OsString::from(".");name.push(path.file_name().unwrap_or_default());name.push(".litetext-lock");path.with_file_name(name)
}
fn edit_name(name:&str)->bool{
    let Some((_,tail))=name.rsplit_once('-')else{return false;};
    let hash=tail.split('.').next().unwrap_or("");
    hash.len()==16 && hash.bytes().all(|c|c.is_ascii_hexdigit())
}
fn namespace(name:&str)->bool{name.starts_with("window-")||name.starts_with("process-")}
fn references(app:&Path)->Result<HashSet<PathBuf>,String>{
    no_links(app)?;
    let mut sessions=vec![app.join("recovery/session.json")];
    let windows=app.join("windows");no_links(&windows)?;
    if windows.exists(){for entry in fs::read_dir(&windows).map_err(|e|e.to_string())?{
        let entry=entry.map_err(|e|e.to_string())?;
        if entry.file_type().map_err(|e|e.to_string())?.is_symlink(){return Err("Symlinked window; reference check incomplete".into());}
        if entry.file_type().map_err(|e|e.to_string())?.is_dir(){sessions.push(entry.path().join("recovery/session.json"));}
    }}
    let mut refs=HashSet::new();
    for path in sessions{
        no_links(&path)?;
        let data=match fs::read(&path){Ok(d)=>d,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e.to_string())};
        if data.len()>64*1024*1024{return Err("Session too large to verify; retained".into());}
        let v:serde_json::Value=serde_json::from_slice(&data).map_err(|_|format!("损坏的会话，已保留全部项目 / Malformed session: {}",path.display()))?;
        if v.get("version").and_then(|v|v.as_u64())!=Some(2){return Err("旧版或未知会话格式，无法完整核查 / Unsupported session schema".into());}
        crate::recovery::load(&path).map_err(|e|e.to_string())?;
        // v1-style named scratch references cannot be safely resolved across
        // historical custom roots, even when carried in a v2 compatibility file.
        for field in ["scratch_meta","scratch_pinned"]{
            if v.get(field).and_then(|v|v.as_array()).is_some_and(|a|!a.is_empty()){return Err("Legacy scratch references present; retained".into());}
        }
        if v.get("scratch_active").is_some_and(|v|!v.is_null()){return Err("Legacy active scratch reference present; retained".into());}
        fn collect(v:&serde_json::Value,out:&mut HashSet<PathBuf>)->Result<(),String>{
            match v{
                serde_json::Value::Object(m)=>for(k,v)in m{
                    if matches!(k.as_str(),"mirror"|"path") && !v.is_null(){
                        let s=v.as_str().ok_or("Invalid session path")?;
                        if !s.is_empty(){let p=PathBuf::from(s);if !p.is_absolute(){return Err("Relative session path; retained".into());}out.insert(crate::linkage::resolved(&p));}
                    }
                    collect(v,out)?;
                },serde_json::Value::Array(a)=>for v in a{collect(v,out)?;},_=>{}
            }Ok(())
        }
        collect(&v,&mut refs)?;
    }Ok(refs)
}
struct Guard { _registry:fs::File,_root:fs::File,_claims:Vec<fs::File> }
fn guard(root:&Path,app:&Path)->Result<Guard,String>{
    no_links(root)?;no_links(app)?;
    let me=crate::new_window::window_key();
    no_links(&app.join("windows.lock"))?;
    let registry=crate::new_window::registry_lock(app).map_err(|e|e.to_string())?;
    let windows=app.join("windows");no_links(&windows)?;
    if windows.is_dir(){for entry in fs::read_dir(&windows).map_err(|e|e.to_string())?{
        let entry=entry.map_err(|e|e.to_string())?;no_links(&entry.path())?;no_links(&entry.path().join("window.lock"))?;
    }}
    if crate::new_window::live_windows(app).map_err(|e|e.to_string())?.iter().any(|id|Some(id)!=me.as_ref()){
        return Err("请先关闭其他 LiteText 窗口 / Close other LiteText windows first".into());
    }
    no_links(&root.join(".litetext-scratch.lock"))?;
    no_links(&root.join(".litetext-claims.lock"))?;
    no_links(&root.join("edits/.namespace-cleanup.lock"))?;
    let root_lock=crate::scratch::root_lock(root).map_err(|e|e.to_string())?;
    let mut claims=Vec::new();
    if let Some(lock)=crate::scratch::edit_claim_gate(root).map_err(|e|e.to_string())?{claims.push(lock);}
    let edits=root.join("edits");no_links(&edits)?;
    if edits.exists() && let Some(lock)=crate::scratch::edit_claim_gate(&edits).map_err(|e|e.to_string())?{claims.push(lock);}
    Ok(Guard{_registry:registry,_root:root_lock,_claims:claims})
}
fn scan(root:&Path,app:&Path,protected:&[PathBuf])->Result<Vec<Candidate>,String>{
    let mut refs=references(app)?;refs.extend(protected.iter().map(|p|crate::linkage::resolved(p)));
    let mut dirs=vec![root.to_path_buf()];let edits=root.join("edits");
    if edits.is_dir(){dirs.push(edits.clone());for e in fs::read_dir(&edits).map_err(|e|e.to_string())?{
        let e=e.map_err(|e|e.to_string())?;
        if e.file_type().map_err(|e|e.to_string())?.is_dir() && e.file_name().to_str().is_some_and(namespace){dirs.push(e.path());}
    }}
    let mut out=Vec::new();let mut count=0;
    for dir in dirs{no_links(&dir)?;for entry in fs::read_dir(&dir).map_err(|e|e.to_string())?{
        count+=1;if count>50_000{return Err("Too many entries; reference check incomplete".into());}
        let entry=entry.map_err(|e|e.to_string())?;let path=entry.path();
        let meta=fs::symlink_metadata(&path).map_err(|e|e.to_string())?;
        if !meta.is_file()||meta.file_type().is_symlink(){continue;}
        let Some(name)=entry.file_name().to_str().map(str::to_owned)else{continue;};
        let lock_target=name.strip_prefix('.').and_then(|n|n.strip_suffix(".litetext-lock")).map(|n|dir.join(n));
        let (protected_path,lock_path)=if let Some(target)=lock_target{
            let target_name=target.file_name().and_then(|s|s.to_str()).unwrap_or("");
            let known=if dir==root{crate::scratch::untitled_number(target_name).is_some()}else{edit_name(target_name)};
            if !known||meta.len()!=0||target.try_exists().map_err(|e|e.to_string())?{continue;}
            (target,path.clone())
        }else{
            if dir==root||!edit_name(&name)||name.starts_with('.') {continue;}
            (path.clone(),sidecar(&path))
        };
        if refs.contains(&crate::linkage::resolved(&path))||refs.contains(&crate::linkage::resolved(&protected_path)){continue;}
        no_links(&lock_path)?;
        let Ok(lock)=fs::OpenOptions::new().read(true).write(true).open(&lock_path)else{continue;};
        if lock.try_lock_exclusive().is_err(){continue;}
        out.push(Candidate{relative:path.strip_prefix(root).map_err(|e|e.to_string())?.to_path_buf(),bytes:meta.len()});
    }}out.sort_by(|a,b|a.relative.cmp(&b.relative));Ok(out)
}
pub(crate) fn inspect(root:&Path,protected:&[PathBuf])->Result<Vec<Candidate>,String>{
    let app=app_root()?;let _guard=guard(root,&app)?;scan(root,&app,protected)
}
pub(crate) fn quarantine(root:&Path,selected:&[PathBuf],protected:&[PathBuf])->Result<String,String>{
    quarantine_at(root,&app_root()?,selected,protected)
}
fn quarantine_at(root:&Path,app:&Path,selected:&[PathBuf],protected:&[PathBuf])->Result<String,String>{
    let _guard=guard(root,app)?;
    let allowed:HashMap<_,_>=scan(root,app,protected)?.into_iter().map(|c|(c.relative,c.bytes)).collect();
    if selected.is_empty(){return Err("No selected items".into());}
    let mut leases=Vec::new();let mut unique=HashSet::new();
    for rel in selected{
        if !unique.insert(rel)||!allowed.contains_key(rel){return Err("Selection changed or is not eligible; retained".into());}
        let src=root.join(rel);no_links(&src)?;
        let name=src.file_name().and_then(|n|n.to_str()).ok_or("Invalid filename")?;
        let lp=if name.ends_with(".litetext-lock"){src.clone()}else{sidecar(&src)};
        let lock=fs::OpenOptions::new().read(true).write(true).open(lp).map_err(|e|e.to_string())?;
        lock.try_lock_exclusive().map_err(|_|"File was claimed; retained")?;leases.push(lock);
    }
    let quarantine=root.join(".litetext-quarantine");no_links(&quarantine)?;
    fs::create_dir_all(&quarantine).map_err(|e|e.to_string())?;
    let batch=tempfile::Builder::new().prefix("batch-").tempdir_in(&quarantine).map_err(|e|e.to_string())?.keep();
    let manifest=serde_json::json!({"version":1,"root":root,"items":selected.iter().map(|rel|serde_json::json!({"relative":rel,"bytes":allowed[rel]})).collect::<Vec<_>>()});
    // Persist a complete plan before moving anything, so partial failures or a
    // crash never leave an untraceable file. Presence in batch indicates moved.
    crate::recovery::atomic_write(&batch.join("manifest.json"),&serde_json::to_vec_pretty(&manifest).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    // Claims remain excluded by gates. Close handles for Windows lock moves.
    drop(leases);
    for rel in selected{
        let src=root.join(rel);no_links(&src)?;
        let meta=fs::symlink_metadata(&src).map_err(|e|e.to_string())?;
        if !meta.is_file()||meta.len()!=allowed[rel]{return Err(format!("File changed; stopped. Recovery plan: {}",batch.display()));}
        let dst=batch.join(rel);if let Some(parent)=dst.parent(){fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
        // Fresh batch + validated relative paths: never overwrite user files.
        if dst.exists(){return Err("Quarantine destination collision".into());}
        fs::rename(&src,&dst).map_err(|e|format!("{e}; recovery plan: {}",batch.display()))?;
    }
    Ok(batch.display().to_string())
}
#[cfg(test)]
mod tests{
    use super::*;
    fn fixture()->(tempfile::TempDir,tempfile::TempDir,PathBuf){
        let base=std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let root=tempfile::tempdir_in(&base).unwrap();let app=tempfile::tempdir_in(&base).unwrap();
        fs::create_dir_all(root.path().join("edits")).unwrap();
        let path=root.path().join("edits/sample-0123456789abcdef.md");fs::write(&path,"unsaved").unwrap();fs::write(sidecar(&path),[]).unwrap();(root,app,path)
    }
    #[test]fn retains_referenced_content_and_plain_drafts(){
        let(root,app,path)=fixture();fs::write(root.path().join("未命名 1.txt"),"draft").unwrap();
        fs::create_dir_all(app.path().join("recovery")).unwrap();
        fs::write(app.path().join("recovery/session.json"),serde_json::json!({"version":2,"files":[],"scratch_meta":[],"scratch_pinned":[],"scratch_active":null,"extra":{"mirror":path}}).to_string()).unwrap();
        assert!(scan(root.path(),app.path(),&[]).unwrap().is_empty());
    }
    #[test]fn quarantines_orphan_and_records_plan_without_deleting(){
        let(root,app,path)=fixture();let rel=path.strip_prefix(root.path()).unwrap().to_path_buf();
        let batch=quarantine_at(root.path(),app.path(),std::slice::from_ref(&rel),&[]).unwrap();
        assert!(!path.exists());assert_eq!(fs::read_to_string(Path::new(&batch).join(&rel)).unwrap(),"unsaved");assert!(Path::new(&batch).join("manifest.json").is_file());
    }
    #[test]fn malformed_sessions_and_live_locks_are_retained(){
        let(root,app,path)=fixture();let lock=fs::OpenOptions::new().read(true).write(true).open(sidecar(&path)).unwrap();lock.try_lock_exclusive().unwrap();
        assert!(scan(root.path(),app.path(),&[]).unwrap().is_empty());drop(lock);
        fs::create_dir_all(app.path().join("recovery")).unwrap();fs::write(app.path().join("recovery/session.json"),"broken").unwrap();
        assert!(scan(root.path(),app.path(),&[]).is_err());assert!(path.exists());
    }
    #[test]fn other_live_windows_block_quarantine(){
        let(root,app,path)=fixture();let window=app.path().join("windows/window-other");fs::create_dir_all(&window).unwrap();
        let lock=fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(window.join("window.lock")).unwrap();lock.try_lock_exclusive().unwrap();
        let rel=path.strip_prefix(root.path()).unwrap().to_path_buf();
        assert!(quarantine_at(root.path(),app.path(),&[rel],&[]).is_err());assert!(path.exists());
    }
    #[cfg(unix)]
    #[test]fn symlinked_quarantine_is_never_written(){
        let(root,app,path)=fixture();let outside=tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(),root.path().join(".litetext-quarantine")).unwrap();
        let rel=path.strip_prefix(root.path()).unwrap().to_path_buf();
        assert!(quarantine_at(root.path(),app.path(),&[rel],&[]).is_err());assert!(path.exists());assert_eq!(fs::read_dir(outside.path()).unwrap().count(),0);
    }
    #[test]fn stale_selection_and_existing_draft_locks_are_not_moved(){

        let(root,app,path)=fixture();let draft=root.path().join("未命名 1.txt");fs::write(&draft,"draft").unwrap();fs::write(sidecar(&draft),[]).unwrap();
        let missing=root.path().join("未命名 9.txt");fs::write(sidecar(&missing),[]).unwrap();
        let candidates=scan(root.path(),app.path(),&[]).unwrap();assert_eq!(candidates.len(),2);
        let rel=path.strip_prefix(root.path()).unwrap().to_path_buf();
        assert!(quarantine_at(root.path(),app.path(),&[rel],std::slice::from_ref(&path)).is_err());assert!(path.exists());
    }
}
