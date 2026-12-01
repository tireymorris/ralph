package gitdiff

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func initGitRepoForCommit(t *testing.T, workDir string) {
	t.Helper()
	runGit := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = workDir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	runGit("init")
	runGit("checkout", "-b", "main")
	runGit("config", "user.name", "Test User")
	runGit("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(workDir, "base.txt"), []byte("base\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit("add", "base.txt")
	runGit("commit", "-m", "base")
}

func TestCommitChangedFilesCommitsUncommittedWork(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	if err := os.WriteFile(filepath.Join(workDir, "feature.go"), []byte("package main\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	committed, err := CommitChangedFiles(workDir, "ralph: feature")
	if err != nil {
		t.Fatalf("CommitChangedFiles() err = %v", err)
	}
	if !committed {
		t.Fatal("CommitChangedFiles() committed = false, want true")
	}

	status := exec.Command("git", "status", "--porcelain")
	status.Dir = workDir
	out, err := status.Output()
	if err != nil {
		t.Fatal(err)
	}
	if got := string(out); got != "" {
		t.Fatalf("git status after commit = %q, want clean", got)
	}
}

func TestCommitChangedFilesIgnoresCommittedUpstreamDivergence(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	runGit := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = workDir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}

	prdPath := filepath.Join(workDir, "prd.json")
	if err := os.WriteFile(prdPath, []byte("{}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit("add", "prd.json")
	runGit("commit", "-m", "add PRD")
	runGit("update-ref", "refs/remotes/origin/main", "HEAD")
	runGit("config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
	runGit("config", "branch.main.remote", "origin")
	runGit("config", "branch.main.merge", "refs/heads/main")
	upstream := exec.Command("git", "rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}")
	upstream.Dir = workDir
	if out, err := upstream.Output(); err != nil || strings.TrimSpace(string(out)) != "origin/main" {
		t.Fatalf("upstream = %q, err = %v; want origin/main", out, err)
	}

	if err := os.WriteFile(filepath.Join(workDir, "committed.txt"), []byte("already committed\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit("add", "committed.txt")
	runGit("commit", "-m", "local commit ahead of origin")
	if err := os.WriteFile(prdPath, []byte("{\"changed\":true}\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	committed, err := CommitChangedFiles(workDir, "ralph: story-1/slice-1")
	if err != nil {
		t.Fatalf("CommitChangedFiles() error = %v, want no error for clean committed divergence", err)
	}
	if committed {
		t.Fatal("CommitChangedFiles() committed = true, want false when only PRD state is modified")
	}

	status := exec.Command("git", "status", "--porcelain")
	status.Dir = workDir
	out, err := status.Output()
	if err != nil {
		t.Fatal(err)
	}
	if got := string(out); got != " M prd.json\n" {
		t.Fatalf("git status after call = %q, want only modified prd.json", got)
	}
}

func TestCommitChangedFilesSkipsPRDState(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	if err := os.WriteFile(filepath.Join(workDir, "prd.json"), []byte("{}"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(workDir, "feature.go"), []byte("package main\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	committed, err := CommitChangedFiles(workDir, "ralph: feature")
	if err != nil {
		t.Fatalf("CommitChangedFiles() err = %v", err)
	}
	if !committed {
		t.Fatal("CommitChangedFiles() committed = false, want true")
	}

	show := exec.Command("git", "show", "--name-only", "--pretty=format:", "HEAD")
	show.Dir = workDir
	out, err := show.Output()
	if err != nil {
		t.Fatal(err)
	}
	got := string(out)
	if strings.Contains(got, "prd.json") {
		t.Fatalf("commit included prd.json: %q", got)
	}
	if !strings.Contains(got, "feature.go") {
		t.Fatalf("commit missing feature.go: %q", got)
	}
}

func TestCommitTrackedChangesDoesNotRetrackUntrackedFile(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	helloPath := filepath.Join(workDir, "hello.txt")
	if err := os.WriteFile(helloPath, []byte("hello world"), 0o644); err != nil {
		t.Fatal(err)
	}
	committed, err := CommitChangedFiles(workDir, "ralph: story-1")
	if err != nil {
		t.Fatalf("CommitChangedFiles() err = %v", err)
	}
	if !committed {
		t.Fatal("CommitChangedFiles() committed = false, want true")
	}

	runGit := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = workDir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	runGit("rm", "--cached", "hello.txt")

	committed, err = CommitRecoveryChanges(workDir, "ralph: recovery fixes")
	if err != nil {
		t.Fatalf("CommitRecoveryChanges() err = %v", err)
	}
	if !committed {
		t.Fatal("CommitRecoveryChanges() committed = false, want true")
	}

	untracked, err := IsUntracked(workDir, "hello.txt")
	if err != nil {
		t.Fatalf("IsUntracked() err = %v", err)
	}
	if !untracked {
		t.Fatal("hello.txt should remain untracked after recovery commit")
	}
}

func TestCommitRecoveryChangesStagesNewUntrackedDeliverables(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	if err := os.WriteFile(filepath.Join(workDir, "delta.txt"), []byte("new\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	committed, err := CommitRecoveryChanges(workDir, "ralph: recovery fixes")
	if err != nil {
		t.Fatalf("CommitRecoveryChanges() err = %v", err)
	}
	if !committed {
		t.Fatal("CommitRecoveryChanges() committed = false, want true")
	}

	untracked, err := IsUntracked(workDir, "delta.txt")
	if err != nil {
		t.Fatalf("IsUntracked() err = %v", err)
	}
	if untracked {
		t.Fatal("delta.txt should be committed by CommitRecoveryChanges")
	}
}

func TestCommitChangedFilesSkipsRalphState(t *testing.T) {
	workDir := t.TempDir()
	initGitRepoForCommit(t, workDir)

	if err := os.MkdirAll(filepath.Join(workDir, ".ralph", "runs", "x"), 0o750); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(workDir, ".ralph", "runs", "x", "meta.json"), []byte("{}"), 0o600); err != nil {
		t.Fatal(err)
	}

	committed, err := CommitChangedFiles(workDir, "ralph: empty")
	if err != nil {
		t.Fatalf("CommitChangedFiles() err = %v", err)
	}
	if committed {
		t.Fatal("CommitChangedFiles() committed = true, want false for ralph-only changes")
	}
}
