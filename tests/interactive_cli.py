"""供 Rust 整合測試使用的有限 PTY 情境，stdout 獨立捕捉以模擬 shell wrapper。"""

import contextlib
import fcntl
import os
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import termios
import time

TIMEOUT_SECONDS = 10
POLL_SECONDS = 0.05
NO_MATCH_WAIT_SECONDS = 0.2
READ_SIZE = 65536
ROWS = 40
COLUMNS = 160
NARROW_COLUMNS = 36
ANSI_CONTROL = re.compile(r"(\x1b\[[\d;?]*[@-~])")
CHECKBOX_ROW = re.compile(r'([> ]) \[([ x])\] "(?:\\.|[^"\\])*" \| \[([^\]]+)\]')
RED, GREEN, YELLOW, CYAN, BRIGHT_MAGENTA = 1, 2, 3, 6, 13
ESCAPE = b"\x1b"
INTERRUPT = b"\x03"
ENTER = b"\r"
ARROW_DOWN = b"\x1b[B"
ARROW_UP = b"\x1b[A"
ACTION_PROMPT = "選擇操作"
MOVE_PROMPT = "選擇要切換的 worktree"
COPY_PROMPT = "選擇要複製變更的來源 worktree"
REFERENCE_PROMPT = "選擇建立 worktree 的分支或標籤"
CREATE_MODE_PROMPT = "選擇建立 worktree 的方式"
BRANCH_PROMPT = "輸入新分支名稱"
DELETE_TARGET_PROMPT = "選取 worktree"
DELETE_MODE_PROMPT = "整批使用哪種刪除方式？"
DELETE_CONFIRM_PROMPT = "確定執行上述刪除？"
BATCH_ROOT_PROMPT = "搜尋根目錄（"
CANCELLED = "已取消操作。"
CD_MARKER = "COPSE_CD:"
PROMPTS = (
    ACTION_PROMPT,
    MOVE_PROMPT,
    REFERENCE_PROMPT,
    CREATE_MODE_PROMPT,
    BRANCH_PROMPT,
    DELETE_TARGET_PROMPT,
    DELETE_MODE_PROMPT,
    DELETE_CONFIRM_PROMPT,
    COPY_PROMPT,
    BATCH_ROOT_PROMPT,
)


class Session:
    """只提供本檔情境所需的輸入、等待提示與完成檢查。"""

    def __init__(self, master, process):
        """追蹤控制終端、子程序與本次互動的截止時間。"""
        self.master = master
        self.process = process
        self.transcript = bytearray()
        self.deadline = time.monotonic() + TIMEOUT_SECONDS

    def _read(self, timeout):
        ready, _, _ = select.select([self.master], [], [], timeout)
        if ready:
            self.transcript.extend(os.read(self.master, READ_SIZE))
        return bool(ready)

    def send(self, keys):
        """將完整按鍵序列送至控制終端。"""
        data = keys.encode() if isinstance(keys, str) else keys
        while data:
            data = data[os.write(self.master, data):]

    def redraw(self, keys):
        """在前一畫面輸出完畢後送鍵，擷取這次操作所引發的重繪。"""
        while self._read(POLL_SECONDS):
            assert time.monotonic() < self.deadline, "前一個畫面未完成"
        start = len(self.transcript)
        self.send(keys)
        assert self._read(TIMEOUT_SECONDS), "按鍵後沒有終端輸出"
        while self._read(POLL_SECONDS):
            assert time.monotonic() < self.deadline, "選單持續重繪"
        return self.transcript[start:]

    def expect(self, text):
        """等待指定提示，逾時或程序提早結束時回報終端紀錄。"""
        expected = text.encode()
        while expected not in self.transcript:
            assert time.monotonic() < self.deadline, f"等待提示逾時：{text}"
            received = self._read(POLL_SECONDS)
            assert received or self.process.poll() is None, f"提示出現前程序已結束：{text}"

    def assert_waiting(self):
        """給 Enter 一次處理時間，確認無匹配時仍等待選擇。"""
        until = time.monotonic() + NO_MATCH_WAIT_SECONDS
        while time.monotonic() < until:
            self._read(POLL_SECONDS)
            assert self.process.poll() is None, "沒有匹配項目時不應結束選單"
        for prompt in PROMPTS[1:]:
            assert prompt.encode() not in self.transcript, f"無匹配卻進入操作：{prompt}"

    def finish(self):
        """等待程序結束並檢查結果輸出沒有互動提示或 ANSI 序列。"""
        while self.process.poll() is None:
            assert time.monotonic() < self.deadline, "互動程序結束逾時"
            self._read(POLL_SECONDS)
        while self._read(0):
            pass
        output = self.process.communicate(timeout=TIMEOUT_SECONDS)[0].decode()
        assert "\x1b" not in output, f"stdout 含 ANSI 序列：{output!r}"
        for prompt in PROMPTS:
            assert prompt not in output, f"互動提示被寫入 stdout：{prompt}"
        return self.process.returncode, output


def _attach_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


@contextlib.contextmanager
def session(binary, repository, *, no_color="1", columns=COLUMNS):
    """提供獨立控制終端，結束或斷言失敗時清理程序與檔案描述符。"""
    master, slave = pty.openpty()
    process = None
    terminal = None
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, columns, 0, 0))
        environment = os.environ | {"TERM": "xterm-256color", "CLICOLOR": "1", "CLICOLOR_FORCE": "0"}
        if no_color is None:
            environment.pop("NO_COLOR", None)
        else:
            environment["NO_COLOR"] = no_color
        process = subprocess.Popen(
            [binary],
            cwd=repository,
            stdin=slave,
            stderr=slave,
            stdout=subprocess.PIPE,
            env=environment,
            # 此獨立測試程序不建立執行緒；fork 後須先取得控制終端再執行 CLI。
            preexec_fn=_attach_terminal,  # noqa: PLW1509
        )
        terminal = Session(master, process)
        yield terminal
        if no_color:
            assert all(ink is None for ink, _ in _painted_text(terminal.transcript)), (
                "設定 NO_COLOR 時選單出現有色文字"
            )
    finally:
        if process is not None:
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    # 程序可能剛好已退出；同步狀態後仍須回收子程序。
                    process.poll()
            process.wait(timeout=TIMEOUT_SECONDS)
            process.stdout.close()
        # 保留 slave 至程序結束，避免不同 Unix 平台將 PTY EOF 回報為 EIO。
        os.close(slave)
        os.close(master)
        if sys.exc_info()[0] is not None and terminal is not None:
            print(terminal.transcript.decode(errors="replace"), file=sys.stderr)


def _painted_text(transcript):
    """依終端實際前景色解析印出的文字，接受基本色與等效的索引色。"""
    foreground = None
    for token in ANSI_CONTROL.split(transcript.decode(errors="replace")):
        if not token.startswith("\x1b["):
            token = token.replace("\r", "").replace("\n", "")
            if token:
                yield foreground, token
        elif token.endswith("m"):
            codes = iter(int(part or 0) for part in token[2:-1].split(";"))
            for code in codes:
                if code in (0, 39):
                    foreground = None
                elif 30 <= code <= 37:
                    foreground = code - 30
                elif 90 <= code <= 97:
                    foreground = code - 90 + 8
                elif code == 38 and next(codes, None) == 5:
                    foreground = next(codes, None)


def _assert_fields(transcript, color, *fields):
    text = "".join(value if ink == color else "\0" for ink, value in _painted_text(transcript))
    for field in fields:
        assert re.search(r"(?<![\w-])" + re.escape(field), text), (
            f"色票 {color!r} 找不到欄位 {field!r}：{text!r}"
        )


def _cursor_and_checks(frame):
    # 一個實體畫面中的游標與勾選記號必須分別指向正確的 worktree。
    text = "".join(value for _, value in _painted_text(frame))
    rows = CHECKBOX_ROW.findall(text)
    return ({branch for cursor, _, branch in rows if cursor == ">"},
            {branch for _, checked, branch in rows if checked == "x"})


def menu_palette(binary, repository, target):
    """核對主選單及建立來源各欄位的實際前景色，並排除未取回的遠端標籤。"""
    with session(binary, repository, no_color="") as terminal:
        terminal.expect("batch-delete")
        _assert_fields(terminal.transcript, YELLOW, "delete", "batch-delete")
        _assert_fields(terminal.transcript, None, "create", "move-to", "copy-changes")
        terminal.send(ENTER)
        terminal.expect("local-v1")
        _assert_fields(terminal.transcript, GREEN, "[Local Branch]")
        _assert_fields(terminal.transcript, CYAN, "[Remote Branch]")
        _assert_fields(terminal.transcript, BRIGHT_MAGENTA, "[Local Tag]")
        _assert_fields(terminal.transcript, None, " main", " origin/main", " local-v1")
        assert b"remote-v1" not in terminal.transcript, "不應連線列出本地不存在的遠端標籤"
        assert b"[Remote Tag]" not in terminal.transcript, "不應顯示無法建立的 Remote Tag"
        terminal.send(ESCAPE)
        code, output = terminal.finish()
        assert code == 0 and CANCELLED in output, output


def wrapped_menus(binary, repository, target):
    """在窄終端驗證中文跨行著色、搜尋目標、多選勾記及刪除警示。"""
    branch = subprocess.check_output(["git", "-C", target, "branch", "--show-current"], text=True).strip()
    with session(binary, repository, no_color=None, columns=NARROW_COLUMNS) as terminal:
        terminal.expect(ACTION_PROMPT)
        terminal.send("mvt\r")
        terminal.expect(MOVE_PROMPT)
        searched = terminal.redraw("中標")
        _assert_fields(searched, GREEN, f"[{branch}]")
        _assert_fields(searched, None, os.path.basename(target))
        terminal.send(ENTER)
        code, output = terminal.finish()
        assert code == 0, output
        markers = [line for line in output.splitlines() if line.startswith(CD_MARKER)]
        assert markers == [CD_MARKER + os.path.realpath(target)], output

    with session(binary, repository, no_color=None) as terminal:
        terminal.expect(ACTION_PROMPT)
        terminal.send("copy\r")
        terminal.expect(COPY_PROMPT)
        terminal.send(ESCAPE)
        code, output = terminal.finish()
        _assert_fields(terminal.transcript, GREEN, f"[{branch}]", "[feature/other]")
        _assert_fields(terminal.transcript, None, os.path.basename(target))
        assert code == 0 and CANCELLED in output, output

    for action in ("delete", "batch-delete"):
        with session(binary, repository, no_color=None, columns=NARROW_COLUMNS) as terminal:
            terminal.expect(ACTION_PROMPT)
            terminal.send(action + "\r")
            if action == "batch-delete":
                terminal.expect(BATCH_ROOT_PROMPT)
                terminal.send(ENTER)
            terminal.expect(DELETE_TARGET_PROMPT)
            terminal.redraw(ARROW_DOWN)
            marked = terminal.redraw(b" ")
            moved = terminal.redraw(ARROW_UP)
            assert _cursor_and_checks(marked) == ({"feature/other"}, {"feature/other"})
            assert _cursor_and_checks(moved) == ({"detached HEAD"}, {"feature/other"})
            for frame in (marked, moved):
                _assert_fields(frame, GREEN, f"[{branch}]", "[feature/other]")
                _assert_fields(frame, None, os.path.basename(repository), os.path.basename(target), "[detached HEAD]")
            terminal.send(ENTER)
            terminal.expect(DELETE_MODE_PROMPT)
            terminal.send(ESCAPE)
            code, output = terminal.finish()
            _assert_fields(terminal.transcript, RED, "強制刪除", "包含未合併分支")
            _assert_fields(terminal.transcript, YELLOW, "刪除")
            _assert_fields(terminal.transcript, None, "保留本地分支", "worktree 與本地分支")
            assert code == 0 and CANCELLED in output, output


def fuzzy_target(binary, repository, target):
    """非連續與中文搜尋必須回到原始目標，且 shell marker 只出現一次。"""
    with session(binary, repository) as terminal:
        terminal.expect(ACTION_PROMPT)
        terminal.send("mvt\r")
        terminal.expect(MOVE_PROMPT)
        terminal.send("中標\r")
        code, output = terminal.finish()
        assert code == 0, output
        markers = [line for line in output.splitlines() if line.startswith(CD_MARKER)]
        assert markers == [CD_MARKER + os.path.realpath(target)], output


def defaults_and_cancellation(binary, repository, target):
    """驗證預設建立流程，以及 Esc 與 Ctrl-C 不同的結束狀態。"""
    for keys, success in [(ESCAPE, True), (INTERRUPT, False)]:
        with session(binary, repository) as terminal:
            terminal.expect(ACTION_PROMPT)
            terminal.send(keys)
            code, output = terminal.finish()
            assert (code == 0) == success, (code, output)
            assert CD_MARKER not in output, output
            if success:
                assert CANCELLED in output, output
    with session(binary, repository) as terminal:
        terminal.expect(ACTION_PROMPT)
        terminal.send(ENTER)
        terminal.expect(REFERENCE_PROMPT)
        terminal.send(ENTER)
        terminal.expect(CREATE_MODE_PROMPT)
        terminal.send(ENTER)
        terminal.expect(BRANCH_PROMPT)
        terminal.send(INTERRUPT)
        code, output = terminal.finish()
        assert code != 0 and CD_MARKER not in output, (code, output)
    with session(binary, repository) as terminal:
        terminal.expect(ACTION_PROMPT)
        terminal.send("copy\r")
        terminal.expect(COPY_PROMPT)
        terminal.send(ENTER)
        terminal.expect("是否包含未追蹤檔案？")
        terminal.send(ESCAPE)
        code, output = terminal.finish()
        assert code == 0 and CANCELLED in output, (code, output)


def no_match(binary, repository, target):
    """沒有搜尋結果時 Enter 不得偷偷選取預設操作。"""
    # 33 是黃色的 ANSI 參數，著色後仍不能用它搜尋到刪除操作。
    for no_color, query in (("1", "zzzzzzzzzz"), (None, "33")):
        with session(binary, repository, no_color=no_color) as terminal:
            terminal.expect(ACTION_PROMPT)
            terminal.send(query)
            terminal.expect(query)
            terminal.send(ENTER)
            terminal.assert_waiting()
            terminal.send(ESCAPE)
            code, output = terminal.finish()
            assert code == 0 and CANCELLED in output, (code, output)
            assert CD_MARKER not in output, output


def _select_delete_target(terminal):
    terminal.expect(ACTION_PROMPT)
    terminal.send(ARROW_DOWN + ENTER)
    terminal.expect(DELETE_TARGET_PROMPT)
    terminal.send(b" " + ENTER)
    terminal.expect(DELETE_MODE_PROMPT)


def delete_mode_cancel(binary, repository, target):
    """取消刪除模式選單，交由 Rust 驗證目標及分支仍存在。"""
    with session(binary, repository) as terminal:
        _select_delete_target(terminal)
        terminal.send(ESCAPE)
        code, output = terminal.finish()
        assert code == 0 and CANCELLED in output, (code, output)


def delete_confirmation_cancel(binary, repository, target):
    """接受保守預設模式後取消最終確認，預覽須即時顯示於終端且不得刪除 worktree 或分支。"""
    with session(binary, repository) as terminal:
        _select_delete_target(terminal)
        terminal.send(ENTER)
        terminal.expect(DELETE_CONFIRM_PROMPT)
        screen = "".join(value for _, value in _painted_text(terminal.transcript))
        assert "即將處理的 worktree" in screen, screen
        assert "刪除方式: ❌  刪除 worktree，保留本地分支" in screen, screen
        assert "強制刪除會永久丟棄" not in screen, screen
        terminal.send(ESCAPE)
        code, output = terminal.finish()
        assert code == 0 and CANCELLED in output, (code, output)


if __name__ == "__main__":
    scenario, binary, repository, target = sys.argv[1:]
    scenarios = {
        "menu_palette": menu_palette,
        "wrapped_menus": wrapped_menus,
        "fuzzy_target": fuzzy_target,
        "defaults_and_cancellation": defaults_and_cancellation,
        "no_match": no_match,
        "delete_mode_cancel": delete_mode_cancel,
        "delete_confirmation_cancel": delete_confirmation_cancel,
    }
    scenarios[scenario](binary, repository, target)
