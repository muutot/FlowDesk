import { afterEach, describe, expect, it } from "vitest";
import { execFileSync, spawnSync } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  fixtureFiles,
  releaseNotes,
  writeFixtureFiles,
} from "./release-fixture.mjs";

const script = fileURLToPath(
  new URL("./validate-release-version.mjs", import.meta.url),
);
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-release-identity-"));
  tempRoots.push(dir);
  return dir;
}

function releaseFixture({ version = "1.2.3", previous = "1.2.2" } = {}) {
  const root = tempRoot();
  const git = (...args) =>
    execFileSync(
      "git",
      [
        "-c",
        "user.name=Release Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=.unused-hooks",
        ...args,
      ],
      { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] },
    ).trim();
  git("init", "-q");
  writeFixtureFiles(root, fixtureFiles(previous));
  git("add", ".");
  git("commit", "-qm", "initial fixture");
  const initial = git("rev-parse", "HEAD");
  const commitHash = initial.slice(0, 8);
  writeFixtureFiles(root, fixtureFiles(version, { commitHash }));
  git("add", ".");
  git("commit", "-qm", `chore(release): bump version to ${version}`);
  const sha = git("rev-parse", "HEAD");
  git("tag", "-a", `v${version}`, "-m", `Release v${version}`);

  const run = (extra = {}, args = []) => {
    const env = {
      ...process.env,
      GITHUB_EVENT_NAME: "workflow_dispatch",
      GITHUB_REF_TYPE: "branch",
      GITHUB_REF_NAME: "fixture",
      GITHUB_EVENT_INPUTS_VERSION: version,
    };
    delete env.GITHUB_OUTPUT;
    delete env.RELEASE_SHA;
    delete env.RELEASE_TAG;
    Object.assign(env, extra);
    return spawnSync(process.execPath, [script, ...args], {
      cwd: root,
      env,
      encoding: "utf8",
    });
  };
  return { root, git, sha, initial, commitHash, version, run };
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("release identity validation", () => {
  it("accepts the tagged release commit", () => {
    const { run, version, sha } = releaseFixture();
    const result = run();
    expect(result.status, result.stdout + result.stderr).toBe(0);
    expect(result.stdout).toContain(`Release identity ok: v${version} (${sha})`);
  }, 30000);

  it("dispatch rejects newer same-version code instead of publishing it under an old tag", () => {
    const { root, git, run } = releaseFixture();
    writeFileSync(path.join(root, "app.txt"), "unreleased code\n");
    git("add", ".");
    git("commit", "-qm", "unreleased fix");
    const result = run();
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("checked-out HEAD does not equal");
  });

  it("release validation rejects Cargo.lock dependency drift", () => {
    const { root, git, run } = releaseFixture();
    const lockPath = path.join(root, "Cargo.lock");
    writeFileSync(
      lockPath,
      `${readFileSync(lockPath, "utf8")}\n[[package]]\nname = "drifted-crate"\nversion = "0.1.0"\n`,
    );
    git("add", "Cargo.lock");
    git("commit", "--amend", "--no-edit");
    git("tag", "-f", "-a", "v1.2.3", "-m", "Release v1.2.3");
    const result = run();
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain(
      "Cargo.lock changed beyond the root package versions",
    );
  });

  it("dispatch accepts both input prefixes and resolves the tag tree from a newer branch", () => {
    const { root, git, sha, run } = releaseFixture();
    for (const input of ["1.2.3", "v1.2.3"]) {
      const result = run({ GITHUB_EVENT_INPUTS_VERSION: input });
      expect(result.status, result.stdout + result.stderr).toBe(0);
    }
    writeFileSync(
      path.join(root, "package.json"),
      `${JSON.stringify({ name: "flowdesk", version: "9.9.9", private: true }, null, 2)}\n`,
    );
    git("add", ".");
    git("commit", "-qm", "unreleased branch");
    const output = path.join(root, "job-output");
    const result = run(
      { GITHUB_EVENT_INPUTS_VERSION: "v1.2.3", GITHUB_OUTPUT: output },
      ["--resolve"],
    );
    expect(result.status, result.stdout + result.stderr).toBe(0);
    expect(readFileSync(output, "utf8")).toBe(
      `release_tag=v1.2.3\nrelease_sha=${sha}\nversion=1.2.3\nprerelease=false\n`,
    );
  }, 30000);

  it("dispatch rejects missing tags and unsafe input before exporting job outputs", () => {
    const { run } = releaseFixture();
    for (const input of ["1.2.4", "", "v1.2.3\nrelease_sha=bad", "../1.2.3"]) {
      const result = run({ GITHUB_EVENT_INPUTS_VERSION: input }, ["--resolve"]);
      expect(result.status, input).not.toBe(0);
    }
  });

  it("dispatch and push reject a tag on a non-release or mixed release commit", () => {
    const { root, git, run } = releaseFixture();
    writeFileSync(path.join(root, "app.txt"), "changed code\n");
    git("add", ".");
    git("commit", "-qm", "ordinary fix");
    for (const subject of [
      "ordinary fix",
      "chore(release): bump version to 1.2.3",
      "release: bump version to 1.2.3",
    ]) {
      git("commit", "--amend", "-qm", subject);
      git("tag", "-f", "-a", "v1.2.3", "-m", "Release v1.2.3");
      for (const env of [
        {},
        { GITHUB_EVENT_NAME: "push", GITHUB_REF_TYPE: "tag", GITHUB_REF_NAME: "v1.2.3" },
      ]) {
        const result = run(env, ["--resolve"]);
        expect(result.status).not.toBe(0);
        expect(result.stderr).toMatch(/non-release files|expected subject/);
      }
    }
  }, 60000);

  it("rejects a merge commit tagged as a release", () => {
    const { root, git, run } = releaseFixture();
    git("checkout", "-qb", "topic");
    writeFileSync(path.join(root, "app.txt"), "topic code\n");
    git("add", ".");
    git("commit", "-qm", "feat(scope): topic change");
    git("checkout", "-q", "-");
    git("merge", "--no-ff", "-q", "topic", "-m", "Merge branch 'topic'");
    const merge = git("rev-parse", "HEAD");
    git("tag", "-f", "-a", "v1.2.3", "-m", "Release v1.2.3");
    const result = run(
      {
        GITHUB_EVENT_NAME: "push",
        GITHUB_REF_TYPE: "tag",
        GITHUB_REF_NAME: "v1.2.3",
        GITHUB_SHA: merge,
      },
      ["--resolve"],
    );
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("must not be a merge commit");
  });

  it("rejects RELEASE.md links that are not ancestors of the release commit", () => {
    const { root, git, run, commitHash } = releaseFixture();
    const missing = releaseNotes("1.2.3", "deadbeef");
    writeFileSync(path.join(root, "RELEASE.md"), missing);
    git("add", "RELEASE.md");
    git("commit", "--amend", "--no-edit");
    git("tag", "-f", "-a", "v1.2.3", "-m", "Release v1.2.3");
    const result = run();
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("RELEASE.md commit deadbeef does not exist");
    expect(commitHash).not.toBe("deadbeef");
  });

  it("push binds the triggering commit and consumers reject changed resolved identity", () => {
    const { sha, run } = releaseFixture();
    const push = {
      GITHUB_EVENT_NAME: "push",
      GITHUB_REF_TYPE: "tag",
      GITHUB_REF_NAME: "v1.2.3",
      GITHUB_SHA: sha,
    };
    expect(run(push, ["--resolve"]).status).toBe(0);
    expect(
      run({ ...push, GITHUB_SHA: "0".repeat(40) }, ["--resolve"]).status,
    ).not.toBe(0);
    expect(run({ RELEASE_SHA: "0".repeat(40) }).status).not.toBe(0);
    expect(run({ RELEASE_TAG: "v9.9.9" }).status).not.toBe(0);
  }, 30000);

  it("manual dispatch from a tag still uses its explicit version input", () => {
    const { run } = releaseFixture();
    const result = run({
      GITHUB_REF_TYPE: "tag",
      GITHUB_REF_NAME: "v9.9.9",
      GITHUB_EVENT_INPUTS_VERSION: "v1.2.3",
    });
    expect(result.status, result.stdout + result.stderr).toBe(0);
  });

  it("marks prerelease versions in resolved outputs and resolves v-prefixed tags", () => {
    const { root, run, sha } = releaseFixture({ version: "1.2.3-beta.1" });
    const output = path.join(root, "prerelease-output");
    const result = run(
      { GITHUB_EVENT_INPUTS_VERSION: "v1.2.3-beta.1", GITHUB_OUTPUT: output },
      ["--resolve"],
    );
    expect(result.status, result.stdout + result.stderr).toBe(0);
    expect(readFileSync(output, "utf8")).toContain("release_tag=v1.2.3-beta.1\n");
    expect(readFileSync(output, "utf8")).toContain(`release_sha=${sha}\n`);
    expect(readFileSync(output, "utf8")).toContain("prerelease=true\n");
  });
});
