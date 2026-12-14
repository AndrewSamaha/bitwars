#!/usr/bin/env node
// Archives the two exact SHAs, instruments only a test module, never checks out
// or changes main, starts services, or reads environment files.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
const root=resolve(dirname(fileURLToPath(import.meta.url)),"..");
const candidate=process.argv[2];
if(!candidate) throw new Error("Usage: node scripts/benchmark-destination-chaining.mjs <candidate SHA>");
const baseline="2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5";
const dir=mkdtempSync(resolve(tmpdir(),"chaining-cost-"));
const harness=readFileSync(resolve(root,"services/rts-engine/src/engine/destination_chaining_bench.rs"));
console.log(`Offline artifacts: ${dir}`);
function run(cmd,args,cwd,env=process.env){
  const r=spawnSync(cmd,args,{cwd,env,encoding:"utf8",maxBuffer:64*1024*1024});
  if(r.status!==0){console.error(r.stdout,r.stderr);throw new Error(`${cmd} exited ${r.status}`);}return r;
}
for(const [label,sha] of [["baseline",baseline],["candidate",candidate]]){
  const checkout=resolve(dir,label);mkdirSync(checkout);
  // Use a binary archive; never round-trip tar through UTF-8.
  const tar=spawnSync("git",["archive","--format=tar",sha],{cwd:root,maxBuffer:64*1024*1024});
  if(tar.status!==0)throw new Error("git archive failed");
  const unpack=spawnSync("tar",["-xf","-","-C",checkout],{input:tar.stdout});
  if(unpack.status!==0)throw new Error("archive extraction failed");
  writeFileSync(resolve(checkout,"services/rts-engine/src/engine/destination_chaining_bench.rs"),harness);
  if(label==="baseline") {
    // Extract the ACTUAL old replacement-only preflight verbatim, adapting only
    // receiver references to borrowed fixture inputs. No timing a fake rejection.
    const source=readFileSync(resolve(checkout,"services/rts-engine/src/engine/convoy.rs"),"utf8");
    const from=source.indexOf("        // Validate the entire order before preempting any member.");
    const to=source.indexOf("        if let Some(reason) = reason {",from);
    if(from<0 || to<0)throw new Error("Baseline preflight source seam changed");
    const body=source.slice(from,to).replace(/self\s*\.state/g,"state").replace(/self\s*\.content/g,"Some(pack)");
    writeFileSync(resolve(checkout,"services/rts-engine/src/engine/destination_chaining_baseline_preflight.rs"),
      "fn baseline_convoy_preflight(command: pb::ConvoyIntent, metadata: &IntentMetadata, state: &GameState, pack: &ContentPack) -> Option<pb::LifecycleReason> {\n"+body+"\n reason\n}\n");
  }

  const module=resolve(checkout,"services/rts-engine/src/engine/mod.rs");
  if(!readFileSync(module,"utf8").includes("mod destination_chaining_bench;"))writeFileSync(module,readFileSync(module,"utf8")+"\n#[cfg(test)]\n#[allow(unexpected_cfgs)]\nmod destination_chaining_bench;\n");
  const env={...process.env,CARGO_TARGET_DIR:process.env.CARGO_TARGET_DIR ?? resolve(dir,"target"),RUSTFLAGS:label==="candidate"?"--cfg destination_chaining_candidate":"--cfg destination_chaining_baseline",CHAINING_BENCH_LABEL:label,CHAINING_BENCH_OUTPUT:resolve(dir,`${label}.csv`)};
  const result=run("cargo",["test","--locked","--release","-p","rts-engine","--lib","offline_destination_cost","--","--ignored","--nocapture"],checkout,env);
  writeFileSync(resolve(dir,`${label}.log`),result.stdout+result.stderr);
  console.log(result.stdout);
}
writeFileSync(resolve(dir,"manifest.json"),JSON.stringify({baseline,candidate,harness:"services/rts-engine/src/engine/destination_chaining_bench.rs",harness_sha256:createHash("sha256").update(harness).digest("hex"),configuration:{deterministic:true,entities:1152,convoy_groups:20,large_groups:4,large_members:256,small_members:2,move_controls:64,sentry_groups:2,sentry_members:16,waypoint_limit:256,tps:20,budget_ms:50,snapshot_ticks:40,max_commands_per_tick:192,warmup:50,samples_per_repeat:600,repeats:3,workloads:["one-leg","mixed-near-limit"]},host:run("uname",["-a"],root).stdout,toolchain:run("rustc",["-Vv"],root).stdout},null,2));
console.log(`Raw CSV timings and compiler logs: ${dir}`);
