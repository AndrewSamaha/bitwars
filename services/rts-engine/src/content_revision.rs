use std::{collections::BTreeMap, path::{Path, PathBuf}};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use crate::content::ContentPack;

pub const ASSET_FILES: &[&str] = &["idle.png", "gray.png", "primary.png", "invariants.png", "invariant-colors.png", "player-colors.json"];
pub const MANIFEST_FORMAT_VERSION: u32 = 3;

pub fn valid_id(id: &str) -> bool {
    id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub fn hash_bytes(bytes: &[u8]) -> String { hex::encode(Sha256::digest(bytes)) }

pub fn canonical_json(value: &Value) -> Result<String> {
    fn append(value: &Value, out: &mut String) -> Result<()> {
        match value {
            Value::Object(map) => {
                out.push('{');
                let mut sorted: Vec<_> = map.iter().collect();
                sorted.sort_unstable_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
                for (index, (key, value)) in sorted.into_iter().enumerate() {
                    if index > 0 { out.push(','); }
                    out.push_str(&serde_json::to_string(key)?); out.push(':'); append(value, out)?;
                }
                out.push('}');
            }
            Value::Array(values) => {
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 { out.push(','); } append(value, out)?;
                }
                out.push(']');
            }
            Value::Number(number) => {
                let value = number.as_f64().context("non-finite manifest number")?;
                anyhow::ensure!(value.is_finite(), "non-finite manifest number");
                out.push_str(ryu_js::Buffer::new().format(value));
            }
            _ => out.push_str(&serde_json::to_string(value)?),
        }
        Ok(())
    }
    let mut out = String::new(); append(value, &mut out)?; Ok(out)
}
pub fn hash_json(value: &Value) -> Result<String> { Ok(hash_bytes(canonical_json(value)?.as_bytes())) }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityManifest {
    pub definition_hash: String,
    pub asset_hash: Option<String>,
    pub files: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format_version: u32,
    pub definitions: Value,
    pub entities: BTreeMap<String, EntityManifest>,
}
#[derive(Clone, Debug)]
pub struct Revision {
    pub manifest: Manifest,
    pub pack: ContentPack,
}

fn immutable_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    if path.exists() {
        anyhow::ensure!(std::fs::read(path)? == bytes, "immutable content collision: {}", path.display());
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().context("missing immutable parent")?)?;
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::now_v7()));
    let result = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(bytes)?; file.sync_all()?; drop(file);
        match std::fs::hard_link(&temp, path) {
            Ok(()) => Ok(()),
            Err(error) if path.exists() => {
                anyhow::ensure!(std::fs::read(path)? == bytes, "immutable content collision: {error}"); Ok(())
            }
            Err(error) => Err(error.into()),
        }
    })();
    let _ = std::fs::remove_file(temp);
    result
}

pub fn revision_root(content_path: &Path) -> PathBuf {
    content_path.parent().unwrap_or(Path::new(".")).join(".revisions")
}

fn recompute_definition_hashes(manifest: &mut Manifest) -> Result<()> {
    for (id, definition) in manifest.definitions["entity_types"].as_object().into_iter().flatten() {
        if let Some(entry) = manifest.entities.get_mut(id) {
            entry.definition_hash = hash_json(definition)?;
        }
    }
    Ok(())
}

fn migrate_v1_definitions(manifest: &mut Manifest, revision: &str) -> Result<()> {
    anyhow::ensure!(manifest.format_version == 1, "unsupported manifest format {}", manifest.format_version);
    let mut definitions = std::mem::take(&mut manifest.definitions);
    crate::content::migrate_legacy_projectile_ids(&mut definitions)
        .with_context(|| format!("retained content revision {revision} needs republishing before restart"))?;
    manifest.definitions = definitions;
    recompute_definition_hashes(manifest)?;
    manifest.format_version = 2;
    Ok(())
}

const MIGRATED_ACCELERATION: f64 = 400.0;

fn migrate_v2_definitions(manifest: &mut Manifest) -> Result<()> {
    anyhow::ensure!(manifest.format_version == 2, "unsupported manifest format {}", manifest.format_version);
    for definition in manifest.definitions["entity_types"].as_object_mut()
        .into_iter().flat_map(|definitions| definitions.values_mut())
    {
        let Some(fields) = definition.as_object_mut() else { continue; };
        if fields.contains_key("acceleration") { continue; }
        let mobile = fields.get("speed").and_then(Value::as_f64).is_some_and(|speed| speed > 0.0);
        fields.insert("acceleration".into(), Value::from(if mobile { MIGRATED_ACCELERATION } else { 0.0 }));
    }
    recompute_definition_hashes(manifest)?;
    manifest.format_version = 3;
    Ok(())
}
impl Revision {
    pub fn bootstrap(content_path: &Path) -> Result<Self> {
        let yaml = std::fs::read(content_path)?;
        let mut definitions: Value = serde_yaml::from_slice(&yaml)?;
        let map = definitions.as_object_mut().context("content definitions must be an object")?;
        for key in ["resource_types", "technologies"] { map.entry(key).or_insert_with(|| serde_json::json!({})); }
        let pack = ContentPack::from_definitions(definitions.clone())?;
        let root = revision_root(content_path);
        let assets = content_path.parent().unwrap_or(Path::new(".")).join("assets");
        let fallback = content_path.parent().unwrap_or(Path::new("."))
            .join("../../apps/web/public/assets/corvette");
        let mut ids: Vec<String> = pack.entity_types.keys().cloned().collect();
        if !ids.iter().any(|id| id == "corvette") { ids.push("corvette".into()); }
        let mut entities = BTreeMap::new();
        let mut originals = vec![(content_path.to_path_buf(), Some(hash_bytes(&yaml)))];
        for id in ids {
            anyhow::ensure!(valid_id(&id), "invalid entity ID {id}");
            let mut files = BTreeMap::new();
            let mut contents = Vec::new();
            let entity_assets = if id == "corvette" && !assets.join(&id).join("idle.png").is_file() {
                fallback.clone()
            } else { assets.join(&id) };
            for filename in ASSET_FILES {
                let path = entity_assets.join(filename);
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let resolved = std::fs::canonicalize(&path)?;
                        let allowed_root = if id == "corvette" && entity_assets == fallback {
                            fallback.parent().context("missing fallback asset root")?
                        } else { assets.as_path() };
                        let resolved_root = std::fs::canonicalize(allowed_root)?;
                        anyhow::ensure!(resolved.starts_with(&resolved_root) && resolved.is_file(),
                            "asset escapes bundle root: {}", path.display());
                        validate_asset(filename, &bytes)?;
                        let file_hash = hash_bytes(&bytes);
                        files.insert((*filename).to_string(), file_hash.clone());
                        originals.push((path, Some(file_hash))); contents.push((*filename, bytes));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => { originals.push((path, None)); }
                    Err(error) => return Err(error.into()),
                }
            }
            if !pack.entity_types.contains_key(&id) && files.is_empty() { continue; }
            let asset_hash = if files.is_empty() { None } else { Some(hash_json(&serde_json::to_value(&files)?)?) };
            if let Some(hash) = &asset_hash {
                for (filename, bytes) in contents { immutable_write(&root.join("bundles").join(&id).join(hash).join(filename), &bytes)?; }
            }
            let definition_hash = definitions["entity_types"].get(&id).map(hash_json).transpose()?.unwrap_or_default();
            entities.insert(id, EntityManifest { definition_hash, asset_hash, files });
        }
        for (path, expected) in originals {
            let current = match std::fs::read(&path) {
                Ok(bytes) => Some(hash_bytes(&bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            };
            anyhow::ensure!(current == expected, "source changed while staging: {}", path.display());
        }
        let manifest = Manifest { format_version: MANIFEST_FORMAT_VERSION, definitions, entities };
        let value = serde_json::to_value(&manifest)?;
        let revision = hash_json(&value)?;
        immutable_write(&root.join(&revision).join("manifest.json"), canonical_json(&value)?.as_bytes())?;
        Self::load(&root, &revision)
    }

    pub fn load(root: &Path, revision: &str) -> Result<Self> {
        Self::load_with(root, revision, |path, _| Ok(std::fs::read(path)?))
    }

    pub(crate) fn load_bounded(root: &Path, revision: &str, manifest: usize, asset: usize, assets: usize) -> Result<Self> {
        use std::io::Read;
        let mut remaining = assets;
        Self::load_with(root, revision, |path, is_asset| {
            let limit = if is_asset { asset.min(remaining) } else { manifest };
            let metadata = std::fs::metadata(path)?;
            anyhow::ensure!(metadata.is_file(), "not a regular revision file: {}", path.display());
            anyhow::ensure!(metadata.len() <= limit as u64, "revision byte limit exceeded at {}", path.display());
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            std::fs::File::open(path)?.take(limit as u64 + 1).read_to_end(&mut bytes)?;
            anyhow::ensure!(bytes.len() <= limit, "revision byte limit exceeded at {}", path.display());
            if is_asset { remaining -= bytes.len(); }
            Ok(bytes)
        })
    }

    fn load_with(root: &Path, revision: &str, mut read: impl FnMut(&Path, bool) -> Result<Vec<u8>>) -> Result<Self> {
        anyhow::ensure!(valid_hash(revision), "invalid candidate revision");
        let bytes = read(&root.join(revision).join("manifest.json"), false).context("retained manifest unavailable")?;
        let value: Value = serde_json::from_slice(&bytes)?;
        anyhow::ensure!(hash_json(&value)? == revision, "manifest revision hash mismatch");
        let mut manifest: Manifest = serde_json::from_value(value)?;
        match manifest.format_version {
            1 => {
                migrate_v1_definitions(&mut manifest, revision)?;
                migrate_v2_definitions(&mut manifest)?;
            }
            2 => migrate_v2_definitions(&mut manifest)?,
            MANIFEST_FORMAT_VERSION => {}
            other => anyhow::bail!("unsupported manifest format {other}"),
        }
        let mut pack = ContentPack::from_definitions(manifest.definitions.clone())
            .with_context(|| format!("retained content revision {revision} is not loadable by this build; republish content before restart"))?;
        for id in pack.entity_types.keys() { anyhow::ensure!(manifest.entities.contains_key(id), "missing manifest entity {id}"); }
        for (id, entry) in &manifest.entities {
            anyhow::ensure!(valid_id(id), "invalid entity ID {id}");
            let expected = manifest.definitions["entity_types"].get(id).map(hash_json).transpose()?;
            anyhow::ensure!(expected.as_deref() == Some(entry.definition_hash.as_str())
                || (id == "corvette" && expected.is_none() && entry.definition_hash.is_empty()), "definition hash mismatch for {id}");
            match &entry.asset_hash {
                None => anyhow::ensure!(entry.files.is_empty(), "unhashed assets for {id}"),
                Some(hash) => {
                    anyhow::ensure!(valid_hash(hash) && !entry.files.is_empty() && hash_json(&serde_json::to_value(&entry.files)?)? == *hash,
                        "asset bundle hash mismatch for {id}");
                    for (filename, expected) in &entry.files {
                        anyhow::ensure!(ASSET_FILES.contains(&filename.as_str()) && valid_hash(expected), "invalid asset entry {id}/{filename}");
                        let bytes = read(&root.join("bundles").join(id).join(hash).join(filename), true)
                            .with_context(|| format!("missing immutable asset {id}/{filename}"))?;
                        anyhow::ensure!(hash_bytes(&bytes) == *expected, "asset hash mismatch for {id}/{filename}");
                        validate_asset(filename, &bytes)?;
                    }
                }
            }
        }
        pack.content_hash = revision.into();
        Ok(Self { manifest, pack })
    }
    pub fn payload(&self, reload_id: &str, tick: u64) -> Value {
        serde_json::json!({"content_version": self.pack.content_hash, "content_revision": self.pack.content_hash,
            "entity_types": self.pack.entity_types, "resource_types": self.pack.resource_types,
            "technologies": self.pack.technologies, "entities": self.manifest.entities,
            "reload_id": reload_id, "activated_tick": tick})
    }
}

fn validate_asset(filename: &str, bytes: &[u8]) -> Result<()> {
    if filename == "player-colors.json" {
        let value: Value = serde_json::from_slice(bytes).context("invalid player-colors.json")?;
        anyhow::ensure!(value.is_object(), "player-colors.json must contain a mapping");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_hash_matches_javascript_numbers_and_sorted_objects() {
        let value: Value = serde_json::from_str(r#"{"z":1.0,"a":{"b":1e-7,"a":1e21},"n":-0.0}"#).unwrap();
        assert_eq!(canonical_json(&value).unwrap(), r#"{"a":{"a":1e+21,"b":1e-7},"n":0,"z":1}"#);
        assert_eq!(hash_bytes(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test]
    fn bootstrap_is_repeatable_and_retained_revision_ignores_disk_changes() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/content/entities.yaml");
        let temp = std::env::temp_dir().join(format!("bitwars-revision-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&temp).unwrap();
        let path = temp.join("entities.yaml");
        std::fs::copy(&source, &path).unwrap();
        std::fs::create_dir_all(temp.join("assets/worker")).unwrap();
        std::fs::copy(source.parent().unwrap().join("assets/worker/primary.png"), temp.join("assets/worker/primary.png")).unwrap();
        let first = Revision::bootstrap(&path).unwrap();
        let second = Revision::bootstrap(&path).unwrap();
        assert_eq!(first.pack.content_hash, second.pack.content_hash);
        std::fs::write(&path, "invalid: content").unwrap();
        let restored = Revision::load(&revision_root(&path), &first.pack.content_hash).unwrap();
        assert_eq!(restored.pack.entity_types.len(), first.pack.entity_types.len());
        let bundle = first.manifest.entities["worker"].asset_hash.as_ref().unwrap();
        let immutable_asset = revision_root(&path).join("bundles/worker").join(bundle).join("primary.png");
        let original_asset = std::fs::read(&immutable_asset).unwrap();
        std::fs::write(&immutable_asset, b"corrupted").unwrap();
        assert!(Revision::load(&revision_root(&path), &first.pack.content_hash).is_err());
        std::fs::write(immutable_asset, original_asset).unwrap();
        let manifest = revision_root(&path).join(&first.pack.content_hash).join("manifest.json");
        std::fs::write(manifest, "{}").unwrap();
        assert!(Revision::load(&revision_root(&path), &first.pack.content_hash).is_err());
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn retained_v1_manifest_migrates_the_authored_projectile_type() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/content/entities.yaml");
        let temp = std::env::temp_dir().join(format!("bitwars-revision-v1-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(temp.join("assets/worker")).unwrap();
        let path = temp.join("entities.yaml");
        std::fs::copy(&source, &path).unwrap();
        std::fs::copy(source.parent().unwrap().join("assets/worker/primary.png"),
            temp.join("assets/worker/primary.png")).unwrap();
        let bootstrap = Revision::bootstrap(&path).unwrap();
        let root = revision_root(&path);
        let manifest_path = root.join(&bootstrap.pack.content_hash).join("manifest.json");
        let mut value: Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        value["format_version"] = Value::from(1);
        let definitions = value["definitions"]["entity_types"].as_object_mut().unwrap();
        for definition in definitions.values_mut() {
            let Some(attacks) = definition.get_mut("combat").and_then(|combat| combat.get_mut("attacks"))
                .and_then(Value::as_array_mut) else { continue; };
            for attack in attacks {
                if attack.get("type").and_then(Value::as_str) == Some("kinetic") {
                    attack["projectile"].as_object_mut().unwrap().remove("entity_type_id");
                }
            }
        }
        let hashes: Vec<(String, String)> = definitions.iter()
            .map(|(id, definition)| (id.clone(), hash_json(definition).unwrap())).collect();
        for (id, hash) in hashes {
            if let Some(entry) = value["entities"].get_mut(&id) {
                entry["definition_hash"] = Value::String(hash);
            }
        }
        let revision = hash_json(&value).unwrap();
        let migrated_dir = root.join(&revision);
        std::fs::create_dir_all(&migrated_dir).unwrap();
        std::fs::write(migrated_dir.join("manifest.json"), canonical_json(&value).unwrap()).unwrap();

        let restored = Revision::load(&root, &revision).unwrap();
        let fighter = restored.pack.get("kinetic_fighter").unwrap();
        let kinetic = fighter.combat.as_ref().unwrap().attacks.iter()
            .find(|attack| attack.attack_type == crate::content::AttackType::Kinetic).unwrap();
        assert_eq!(kinetic.projectile.as_ref().unwrap().entity_type_id, "kinetic_projectile");
        std::fs::remove_dir_all(temp).unwrap();
    }

    fn retained_fixture(tag: &str) -> (PathBuf, PathBuf) {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/content/entities.yaml");
        let temp = std::env::temp_dir().join(format!("bitwars-revision-{tag}-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(temp.join("assets/worker")).unwrap();
        let path = temp.join("entities.yaml");
        std::fs::copy(&source, &path).unwrap();
        std::fs::copy(source.parent().unwrap().join("assets/worker/primary.png"),
            temp.join("assets/worker/primary.png")).unwrap();
        (temp, path)
    }

    fn retained_manifest_at(path: &Path, format_version: u32) -> (PathBuf, String, Value) {
        let bootstrap = Revision::bootstrap(path).unwrap();
        let root = revision_root(path);
        let manifest_path = root.join(&bootstrap.pack.content_hash).join("manifest.json");
        let mut value: Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        value["format_version"] = Value::from(format_version);
        let definitions = value["definitions"]["entity_types"].as_object_mut().unwrap();
        for definition in definitions.values_mut() {
            definition.as_object_mut().unwrap().remove("acceleration");
        }
        let hashes: Vec<(String, String)> = definitions.iter()
            .map(|(id, definition)| (id.clone(), hash_json(definition).unwrap())).collect();
        for (id, hash) in hashes {
            if let Some(entry) = value["entities"].get_mut(&id) {
                entry["definition_hash"] = Value::String(hash);
            }
        }
        let revision = hash_json(&value).unwrap();
        let directory = root.join(&revision);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("manifest.json"), canonical_json(&value).unwrap()).unwrap();
        (root, revision, value)
    }

    #[test]
    fn v2_manifest_gains_acceleration_and_recomputes_definition_hashes() {
        let (temp, path) = retained_fixture("v2-acceleration");
        let (root, revision, original) = retained_manifest_at(&path, 2);
        let restored = Revision::load(&root, &revision).unwrap();
        assert_eq!(restored.manifest.format_version, 3);
        for (id, definition) in restored.manifest.definitions["entity_types"].as_object().unwrap() {
            let injected = definition["acceleration"].as_f64().expect("acceleration injected for {id}");
            let speed = definition["speed"].as_f64().unwrap();
            assert_eq!(injected, if speed > 0.0 { 400.0 } else { 0.0 }, "entity {id} migration value");
            assert_eq!(restored.pack.get(id).unwrap().acceleration as f64, injected, "entity {id} pack value");
            assert_eq!(restored.manifest.entities[id].definition_hash, hash_json(definition).unwrap(),
                "entity {id} definition hash recomputed after injection");
        }
        let on_disk: Value = serde_json::from_slice(
            &std::fs::read(root.join(&revision).join("manifest.json")).unwrap()).unwrap();
        assert_eq!(on_disk, original, "the on-disk manifest is never rewritten");
        assert_eq!(hash_json(&on_disk).unwrap(), revision, "the revision hash is unchanged by migration");
        assert_eq!(restored.pack.content_hash, revision);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn static_only_v2_manifest_gains_zero_acceleration() {
        let temp = std::env::temp_dir().join(format!("bitwars-revision-static-{}", uuid::Uuid::now_v7()));
        let definitions = serde_json::json!({"entity_types": {
            "monolith": {"fog_memory": "retain_last_known", "speed": 0.0, "stop_radius": 1.0,
                         "mass": 1.0, "health": 10.0},
            "ruin": {"fog_memory": "retain_last_known", "speed": 0.0, "stop_radius": 1.0,
                     "mass": 1.0, "health": 10.0},
        }, "resource_types": {}, "technologies": {}});
        let entities: BTreeMap<String, EntityManifest> = definitions["entity_types"].as_object().unwrap().iter()
            .map(|(id, definition)| (id.clone(), EntityManifest {
                definition_hash: hash_json(definition).unwrap(), asset_hash: None, files: BTreeMap::new(),
            }))
            .collect();
        let value = serde_json::to_value(Manifest { format_version: 2, definitions, entities }).unwrap();
        let revision = hash_json(&value).unwrap();
        std::fs::create_dir_all(temp.join(&revision)).unwrap();
        std::fs::write(temp.join(&revision).join("manifest.json"), canonical_json(&value).unwrap()).unwrap();
        let restored = Revision::load(&temp, &revision).unwrap();
        assert_eq!(restored.manifest.format_version, 3);
        for (id, definition) in restored.manifest.definitions["entity_types"].as_object().unwrap() {
            assert_eq!(definition["acceleration"].as_f64(), Some(0.0), "static entity {id} gains zero acceleration");
            assert_eq!(restored.manifest.entities[id].definition_hash, hash_json(definition).unwrap());
        }
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn v1_manifest_chains_through_both_migrations() {
        let (temp, path) = retained_fixture("v1-chain");
        let (root, revision, _) = retained_manifest_at(&path, 1);
        let restored = Revision::load(&root, &revision).unwrap();
        assert_eq!(restored.manifest.format_version, 3);
        let kinetic = restored.pack.get("kinetic_fighter").unwrap();
        assert_eq!(kinetic.acceleration, 400.0, "v1 chain gains acceleration after the projectile migration");
        let definitions = restored.manifest.definitions["entity_types"].as_object().unwrap();
        for (id, definition) in definitions {
            assert!(definition.get("acceleration").is_some(), "entity {id} gained acceleration through the v1 chain");
            assert_eq!(restored.manifest.entities[id].definition_hash, hash_json(definition).unwrap(),
                "entity {id} definition hash recomputed after chaining");
        }
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn tampered_manifest_still_fails_before_migration() {
        let (temp, path) = retained_fixture("tampered");
        let (root, revision, mut value) = retained_manifest_at(&path, 2);
        value["definitions"]["entity_types"]["worker"]["speed"] = Value::from(1);
        std::fs::write(root.join(&revision).join("manifest.json"), canonical_json(&value).unwrap()).unwrap();
        let error = Revision::load(&root, &revision).unwrap_err();
        assert!(format!("{error:#}").contains("manifest revision hash mismatch"), "unexpected error: {error}");
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn unknown_future_manifest_format_is_still_rejected() {
        let (temp, path) = retained_fixture("future");
        let (root, revision, _) = retained_manifest_at(&path, 4);
        let error = Revision::load(&root, &revision).unwrap_err();
        assert!(format!("{error:#}").contains("unsupported manifest format 4"), "unexpected error: {error}");
        std::fs::remove_dir_all(temp).unwrap();
    }

    fn retained_manifest_with(definitions: Value, format_version: u32, temp: &Path) -> (PathBuf, String) {
        let entities: BTreeMap<String, EntityManifest> = definitions["entity_types"].as_object().unwrap().iter()
            .map(|(id, definition)| (id.clone(), EntityManifest {
                definition_hash: hash_json(definition).unwrap(), asset_hash: None, files: BTreeMap::new(),
            }))
            .collect();
        let value = serde_json::to_value(Manifest { format_version, definitions, entities }).unwrap();
        let revision = hash_json(&value).unwrap();
        std::fs::create_dir_all(temp.join(&revision)).unwrap();
        std::fs::write(temp.join(&revision).join("manifest.json"), canonical_json(&value).unwrap()).unwrap();
        (temp.to_path_buf(), revision)
    }

    #[test]
    fn retained_revision_load_rejects_zero_acceleration_on_a_mobile_type() {
        let temp = std::env::temp_dir().join(format!("bitwars-revision-invariant-{}", uuid::Uuid::now_v7()));
        let (root, revision) = retained_manifest_with(serde_json::json!({"entity_types": {
            "skiff": {"fog_memory": "forget_when_hidden", "speed": 90.0, "acceleration": 0.0,
                      "stop_radius": 0.75, "mass": 1.0, "health": 10.0},
        }, "resource_types": {}, "technologies": {}}), 3, &temp);
        let error = format!("{:#}", Revision::load(&root, &revision).unwrap_err());
        assert!(error.contains("skiff") && error.contains("acceleration must be positive when speed is positive"),
            "unexpected error: {error}");
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn retained_revision_load_rejects_positive_acceleration_on_a_static_type() {
        let temp = std::env::temp_dir().join(format!("bitwars-revision-static-invariant-{}", uuid::Uuid::now_v7()));
        let (root, revision) = retained_manifest_with(serde_json::json!({"entity_types": {
            "monolith": {"fog_memory": "retain_last_known", "speed": 0.0, "acceleration": 400.0,
                         "stop_radius": 1.0, "mass": 1.0, "health": 10.0},
        }, "resource_types": {}, "technologies": {}}), 3, &temp);
        let error = format!("{:#}", Revision::load(&root, &revision).unwrap_err());
        assert!(error.contains("monolith") && error.contains("acceleration must be zero when speed is zero"),
            "unexpected error: {error}");
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn bootstrap_rejects_a_mobile_type_without_acceleration() {
        let (temp, path) = retained_fixture("bootstrap-invariant");
        let yaml = std::fs::read_to_string(&path).unwrap();
        let mut definitions: Value = serde_yaml::from_str(&yaml).unwrap();
        definitions["entity_types"]["worker"].as_object_mut().unwrap().remove("acceleration");
        std::fs::write(&path, serde_yaml::to_string(&definitions).unwrap()).unwrap();
        let error = format!("{:#}", Revision::bootstrap(&path).unwrap_err());
        assert!(error.contains("worker") && error.contains("acceleration must be positive when speed is positive"),
            "unexpected error: {error}");
        std::fs::remove_dir_all(temp).unwrap();
    }
}

