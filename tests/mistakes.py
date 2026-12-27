#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Puts single mistakes into copies of src/ and sees whether the tests notice.

Runs in the container: ./dev tests/mistakes.py [part of a name]
As many at the same time as the container has processors, each in a copy below build/.
A line of the result: number, file, mistake, then the groups of tests that noticed, with the number
of their tests that failed, or "NOT NOTICED".
Mistakes that change nothing a caller could see have the reason with them.
Fails if another one is not noticed, or if one of these is.
"""
import collections
import concurrent.futures
import json
import os
import queue
import re
import shutil
import signal
import subprocess
import sys
import tempfile

# In seconds of processor time, so it does not matter how much else is running. A group needs 3, and
# tests with two threads give up by themselves after 30 s.
LIMIT = 90

FILES = "numbers", "range", "pages", "ring"

# (file, name, text as it is, text with the mistake). The text has to be there exactly once.
# A fifth entry says why the change has no effect.
MISTAKES = [
    ("numbers", "request: numbers of two swapped", "GiveUp = 4,\n    /// There is no answer.\n    End = 5,", "GiveUp = 5,\n    /// There is no answer.\n    End = 4,"),
    ("numbers", "request: number changed", "Nothing = 0,", "Nothing = 7,"),
    ("numbers", "request: one is not in the list", "        Self::End,\n        Self::LookAtPage,\n    ];", "        Self::End,\n        Self::End,\n    ];"),
    ("numbers", "request: only the lowest 32 bits count", "*request as u64 == number)", "*request as u64 == number & 0xffff_ffff)"),
    ("numbers", "request: the highest bit does not count", "*request as u64 == number)", "*request as u64 == number & !REFUSED)"),
    ("numbers", "request: larger numbers taken too", "*request as u64 == number)", "*request as u64 == number.min(6))"),
    ("numbers", "request: wrong error for an unknown one", ".ok_or(Error::NoSuchRequest)", ".ok_or(Error::Length)"),
    ("numbers", "request: wrong name", '"read buffer"', '"write buffer"'),
    ("numbers", "error: numbers of two swapped", "Missing = 4,\n    /// The kernel is to write to a page that the program itself cannot write.\n    ReadOnly = 5,", "Missing = 5,\n    /// The kernel is to write to a page that the program itself cannot write.\n    ReadOnly = 4,"),
    ("numbers", "error: wrong name", '"missing page"', '"read-only page"'),
    ("numbers", "answer: an error is another bit", "REFUSED: u64 = 1 << 63", "REFUSED: u64 = 1 << 62"),
    ("numbers", "answer: a large value looks like an error", "Ok(value) => value & !REFUSED,", "Ok(value) => value,"),
    ("numbers", "answer: an error looks like a value", "REFUSED | error as u64", "error as u64"),
    ("numbers", "largest length: one byte more", "LARGEST: u64 = 64 * 1024;", "LARGEST: u64 = 64 * 1024 + 1;"),
    ("numbers", "largest length: one byte less", "LARGEST: u64 = 64 * 1024;", "LARGEST: u64 = 64 * 1024 - 1;"),
    ("numbers", "layout: the two counts swapped", "ASKED: usize = 0;", "ASKED: usize = 8;"),
    ("numbers", "layout: count of answers somewhere else", "ANSWERED: usize = 8;", "ANSWERED: usize = 16;"),
    ("numbers", "layout: half as many places", "PLACES: usize = 32;", "PLACES: usize = 16;"),
    ("numbers", "layout: more places than the page has room for", "PLACES: usize = 32;", "PLACES: usize = 64;"),
    ("numbers", "layout: places not a power of two", "PLACES: usize = 32;", "PLACES: usize = 33;"),
    ("numbers", "layout: places start later", "FIRST_PLACE: usize = 64;", "FIRST_PLACE: usize = 128;"),
    ("numbers", "layout: larger places", "PLACE_SIZE: usize = 64;", "PLACE_SIZE: usize = 72;"),
    ("numbers", "layout: number where an argument is", "NUMBER: usize = 0;", "NUMBER: usize = 8;"),
    ("numbers", "layout: arguments start at the number", "FIRST_ARGUMENT: usize = 8;", "FIRST_ARGUMENT: usize = 0;"),
    ("numbers", "layout: answer over the last argument", "ANSWER: usize = 56;", "ANSWER: usize = 48;"),

    ("range", "end: the whole lower half", "(1 << 47) - PAGE_SIZE;", "1 << 47;"),
    ("range", "end: one page less", "(1 << 47) - PAGE_SIZE;", "(1 << 47) - 2 * PAGE_SIZE;"),
    ("range", "end: one byte more", "(1 << 47) - PAGE_SIZE;", "(1 << 47) - PAGE_SIZE + 1;"),
    ("range", "end: 48 bits", "(1 << 47) - PAGE_SIZE;", "(1 << 48) - PAGE_SIZE;"),
    ("range", "length: 0 allowed", "if length == 0 || length > LARGEST {", "if length > LARGEST {"),
    ("range", "length: any allowed", "if length == 0 || length > LARGEST {", "if length == 0 || length > PROGRAM_END {"),
    ("range", "length: largest not allowed", "length > LARGEST {", "length >= LARGEST {"),
    ("range", "length: only the lowest 32 bits checked", "length > LARGEST {", "length as u32 as u64 > LARGEST {"),
    ("range", "bounds: sum that overflows", "if start > PROGRAM_END - length {", "if start.wrapping_add(length) > PROGRAM_END {"),
    ("range", "bounds: signed numbers", "if start > PROGRAM_END - length {", "if start as i64 > (PROGRAM_END - length) as i64 {"),
    ("range", "bounds: only the start", "if start > PROGRAM_END - length {", "if start >= PROGRAM_END {"),
    ("range", "bounds: only the end", "if start > PROGRAM_END - length {", "if start.wrapping_add(length - 1) >= PROGRAM_END {"),
    ("range", "bounds: last byte not allowed", "if start > PROGRAM_END - length {", "if start >= PROGRAM_END - length {"),
    ("range", "bounds: one byte too many", "if start > PROGRAM_END - length {", "if start > PROGRAM_END - length + 1 {"),
    ("range", "bounds: looked at before the length", "        if length == 0 || length > LARGEST {\n", "        if start >= PROGRAM_END {\n            return Err(Error::Bounds);\n        }\n        if length == 0 || length > LARGEST {\n"),
    ("range", "bounds: wrong error", "return Err(Error::Bounds);", "return Err(Error::Length);"),
    ("range", "result: another start", "Ok(Self { start, length })", "Ok(Self { start: start & !7, length })"),
    ("range", "result: another length", "Ok(Self { start, length })", "Ok(Self { start, length: length.next_multiple_of(8) })"),
    ("range", "control", "        Ok(Self { start, length })", "        let length = if length > LARGEST { LARGEST } else { length };\n        Ok(Self { start, length })",
     "put in to see that a change alone is not taken for a mistake: the length is that small already"),

    ("pages", "pieces: room for one page less", "(LARGEST / PAGE_SIZE) as usize + 1;", "(LARGEST / PAGE_SIZE) as usize;"),
    ("pages", "pieces: room for one page more", "(LARGEST / PAGE_SIZE) as usize + 1;", "(LARGEST / PAGE_SIZE) as usize + 2;",
     "the pieces end with the length, not with the room"),
    ("pages", "pieces: start at the page border", "let mut offset = self.range.start() % PAGE_SIZE;", "let mut offset = 0 * self.range.start();"),
    ("pages", "pieces: offset in every page", "            offset = 0;\n", ""),
    ("pages", "pieces: over the end of the page", "length: left.min(PAGE_SIZE - offset),", "length: left.min(PAGE_SIZE),"),
    ("pages", "pieces: last page always whole", "length: left.min(PAGE_SIZE - offset),", "length: if left == 0 { 0 } else { PAGE_SIZE - offset },"),
    ("pages", "pieces: never end", "            left -= piece.length;\n", ""),
    ("pages", "pieces: also those without bytes", "(piece.length > 0).then_some(piece)", "Some(piece)"),

    ("pages", "pages: last one left out", "for page in first..=last {", "for page in first..last {"),
    ("pages", "pages: only the first one", "for page in first..=last {", "for page in first..=first.min(last) {"),
    ("pages", "pages: only the first and the last", "for page in first..=last {", "for page in [first, last] {"),
    ("pages", "pages: one more after a page border", "(range.start() + range.length() - 1) / PAGE_SIZE", "(range.start() + range.length()) / PAGE_SIZE"),
    ("pages", "pages: counted from the length alone", "(range.start() + range.length() - 1) / PAGE_SIZE", "first + (range.length() - 1) / PAGE_SIZE"),
    ("pages", "pages: address of the first for all", "find_page(page, access,", "find_page(first, access,"),
    ("pages", "pages: all in the same place", "pages[(page - first) as usize]", "pages[(page - page) as usize]"),
    ("pages", "pages: all read for reading", "find_page(page, access, cr3, &mut read)?", "find_page(page, if access == Access::Write { Access::Read } else { access }, cr3, &mut read)?"),

    ("pages", "bits: another one for present", "PRESENT: u64 = 1 << 0;", "PRESENT: u64 = 1 << 5;"),
    ("pages", "bits: another one for writable", "WRITABLE: u64 = 1 << 1;", "WRITABLE: u64 = 1 << 6;"),
    ("pages", "bits: another one for user", "USER: u64 = 1 << 2;", "USER: u64 = 1 << 3;"),
    ("pages", "bits: another one for large", "LARGE: u64 = 1 << 7;", "LARGE: u64 = 1 << 8;"),
    ("pages", "bits: address with the highest bits", "0x000f_ffff_ffff_f000", "0xffff_ffff_ffff_f000"),
    ("pages", "bits: address of 48 bits", "0x000f_ffff_ffff_f000", "0x0000_ffff_ffff_f000"),
    ("pages", "bits: address with the lowest bits", "0x000f_ffff_ffff_f000", "0x000f_ffff_ffff_ffff"),

    ("pages", "walk: lowest bits of cr3 kept", "let mut address = cr3 & ADDRESS;", "let mut address = cr3;"),
    ("pages", "walk: starts at the lowest level", "for level in (0..4).rev() {", "for level in 0..4 {"),
    ("pages", "walk: highest level left out", "for level in (0..4).rev() {", "for level in (0..3).rev() {"),
    ("pages", "walk: lowest level left out", "for level in (0..4).rev() {", "for level in (1..4).rev() {"),
    ("pages", "walk: 8 bits for each level", "(page >> (9 * level)) % 512", "(page >> (8 * level)) % 512"),
    ("pages", "walk: only half of each table", "(page >> (9 * level)) % 512", "(page >> (9 * level)) % 256"),
    ("pages", "walk: goes on in the next table", "(page >> (9 * level)) % 512", "(page >> (9 * level)) % 1024"),
    ("pages", "walk: entries of 4 bytes", "read(address + index * 8)", "read(address + index * 4)"),
    ("pages", "walk: entry read again for the address", "address = entry & ADDRESS;", "address = read(address + index * 8) & ADDRESS;"),
    ("pages", "present: not looked at", "entry & PRESENT == 0 || entry & USER == 0", "entry & USER == 0"),
    ("pages", "present: only at the lowest level", "entry & PRESENT == 0 ||", "level == 0 && entry & PRESENT == 0 ||"),
    ("pages", "present: not at the lowest level", "entry & PRESENT == 0 ||", "level > 0 && entry & PRESENT == 0 ||"),
    ("pages", "user: not looked at", "entry & PRESENT == 0 || entry & USER == 0", "entry & PRESENT == 0"),
    ("pages", "user: only at the lowest level", "|| entry & USER == 0 ||", "|| level == 0 && entry & USER == 0 ||"),
    ("pages", "user: only at the highest level", "|| entry & USER == 0 ||", "|| level == 3 && entry & USER == 0 ||"),
    ("pages", "user: not at the lowest level", "|| entry & USER == 0 ||", "|| level > 0 && entry & USER == 0 ||"),
    ("pages", "large: taken for a table", " || (level > 0 && entry & LARGE != 0)", ""),
    ("pages", "large: refused at the lowest level too", "(level > 0 && entry & LARGE != 0)", "(entry & LARGE != 0)"),
    ("pages", "large: 1 GiB taken for a table", "level > 0 && entry & LARGE", "level != 2 && level > 0 && entry & LARGE"),
    ("pages", "large: 2 MiB taken for a table", "level > 0 && entry & LARGE", "level > 1 && entry & LARGE"),
    ("pages", "large: bit of the highest level ignored", "level > 0 && entry & LARGE", "level != 3 && level > 0 && entry & LARGE"),
    ("pages", "missing: wrong error", "return Err(Error::Missing);", "return Err(Error::ReadOnly);"),
    ("pages", "writable: only the lowest level counts", "writable &= entry & WRITABLE != 0;", "writable = entry & WRITABLE != 0;"),
    ("pages", "writable: never", "let mut writable = true;", "let mut writable = false;"),
    ("pages", "writable: one level is enough", "writable &= entry & WRITABLE != 0;", "writable = (level < 3 && writable) || entry & WRITABLE != 0;"),
    ("pages", "writable: the highest level does not count", "writable &= entry & WRITABLE != 0;", "writable &= level == 3 || entry & WRITABLE != 0;"),
    ("pages", "writable: not looked at", "if access == Access::Write && !writable {", "if false && access == Access::Write && !writable {"),
    ("pages", "writable: needed for reading too", "if access == Access::Write && !writable {", "if !writable {"),
    ("pages", "writable: needed for reading only", "if access == Access::Write && !writable {", "if access == Access::Read && !writable {"),
    ("pages", "writable: wrong error", "return Err(Error::ReadOnly);", "return Err(Error::Missing);"),

    ("ring", "page: reads are not in order", "Ordering::Acquire", "Ordering::Relaxed",
     "the CPU keeps the order of reads by itself, and the compiler made the same instructions of both"),
    ("ring", "page: writes are not in order", "Ordering::Release", "Ordering::Relaxed",
     "the CPU keeps the order of writes by itself, and the compiler made the same instructions of both"),
    ("ring", "page: writes to the word before", "self[word].store(", "self[word - 1].store("),
    ("ring", "new: any number of places", "            assert!(N.is_power_of_two());\n", "",
     "a check while building: 32 is a power of two, and so are 1, 2 and 4 in the tests"),
    ("ring", "new: places may be outside the page", "            assert!(FIRST_PLACE + N * PLACE_SIZE <= PAGE_SIZE as usize);\n", "",
     "a check while building: all numbers of places in use fit"),
    ("ring", "new: first request left out", "Self { page, taken: 0 }", "Self { page, taken: 1 }"),

    ("ring", "round: other count read", "self.page.read(ASKED / 8)", "self.page.read(ANSWERED / 8)"),
    ("ring", "round: count of the page used as it is", "asked.wrapping_sub(self.taken);", "asked;"),
    ("ring", "round: requests taken back are none", "asked.wrapping_sub(self.taken);", "asked.saturating_sub(self.taken);"),
    ("ring", "round: difference without a sign", "asked.wrapping_sub(self.taken);", "asked.abs_diff(self.taken);"),
    ("ring", "round: any number of requests", "if waiting > N as u64 {", "if false {"),
    ("ring", "round: one more than there are places", "if waiting > N as u64 {", "if waiting > N as u64 + 1 {"),
    ("ring", "round: full page refused", "if waiting > N as u64 {", "if waiting >= N as u64 {"),
    ("ring", "round: signed numbers", "if waiting > N as u64 {", "if waiting as i64 > N as i64 {"),
    ("ring", "round: as many as fit instead of none", "            return Err(Error::Announced);\n        }", "            return Ok(Round {\n                ring: self,\n                left: N as u64,\n            });\n        }"),
    ("ring", "round: count read twice", "            ring: self,\n            left: waiting,", "            left: self.page.read(ASKED / 8).wrapping_sub(self.taken),\n            ring: self,"),
    ("ring", "round: one request left for later", "left: waiting,", "left: waiting.saturating_sub(1),"),
    ("ring", "round: wrong error", "return Err(Error::Announced);", "return Err(Error::Length);"),

    ("ring", "take: never ends", "self.left = self.left.checked_sub(1)?;", "self.left.checked_sub(1)?;"),
    ("ring", "take: count read for each request", "self.left = self.left.checked_sub(1)?;", "self.left = self.ring.page.read(ASKED / 8).wrapping_sub(self.ring.taken).checked_sub(1)?;"),
    ("ring", "take: goes on after the last place", "self.ring.taken % N as u64", "self.ring.taken"),
    ("ring", "take: last place never used", "self.ring.taken % N as u64", "self.ring.taken % (N as u64 - 1).max(1)"),
    ("ring", "take: place after the next one", "self.ring.taken % N as u64", "(self.ring.taken + 1) % N as u64"),
    ("ring", "take: place from the count in the page", "self.ring.taken % N as u64", "page.read(ANSWERED / 8) % N as u64"),
    ("ring", "take: place from the count in the page, not checked", "(self.ring.taken % N as u64) as usize", "(page.read(ANSWERED / 8) as usize)"),
    ("ring", "take: same request again", "        self.ring.taken += 1;\n", ""),
    ("ring", "take: number read twice", "number: page.read(place + NUMBER / 8),", "number: page.read(place + NUMBER / 8).max(page.read(place + NUMBER / 8)),"),
    ("ring", "take: arguments read twice", "core::array::from_fn(|n| page.read(place + FIRST_ARGUMENT / 8 + n))", "core::array::from_fn(|n| page.read(place + FIRST_ARGUMENT / 8 + n).min(page.read(place + FIRST_ARGUMENT / 8 + n)))"),
    ("ring", "take: arguments in the other order", "FIRST_ARGUMENT / 8 + n))", "FIRST_ARGUMENT / 8 + ARGUMENTS - 1 - n))"),

    ("ring", "request: look at the page inside the page", "            Request::LookAtPage => Err(Error::NoSuchRequest),\n", ""),
    ("ring", "request: look at the page refused with another error", "Request::LookAtPage => Err(Error::NoSuchRequest),", "Request::LookAtPage => Err(Error::Announced),"),

    ("ring", "answer: not written", "        self.page.write(self.place + ANSWER / 8, to_word(answer));\n", "        let _ = to_word(answer);\n"),
    ("ring", "answer: in the first place", "self.page.write(self.place + ANSWER / 8,", "self.page.write(FIRST_PLACE / 8 + ANSWER / 8,"),
    ("ring", "answer: error without its number", "to_word(answer)", "to_word(answer.map_err(|_| Error::NoSuchRequest))"),
    ("ring", "answer: count not written", "        self.page.write(ANSWERED / 8, self.answered);\n", ""),
    ("ring", "answer: count one too small", "self.page.write(ANSWERED / 8, self.answered);", "self.page.write(ANSWERED / 8, self.answered - 1);"),
    ("ring", "answer: count one more than that in the page", "self.page.write(ANSWERED / 8, self.answered);", "self.page.write(ANSWERED / 8, self.page.read(ANSWERED / 8).wrapping_add(1));"),
    ("ring", "answer: count written first", "        self.page.write(self.place + ANSWER / 8, to_word(answer));\n        self.page.write(ANSWERED / 8, self.answered);\n", "        self.page.write(ANSWERED / 8, self.answered);\n        self.page.write(self.place + ANSWER / 8, to_word(answer));\n"),
]


def workers():
    """As many as the container may use processors: its limit is a share of time, not a number of processors."""
    allowed = len(os.sched_getaffinity(0))
    with open("/sys/fs/cgroup/cpu.max") as f:
        quota, period = f.read().split()
    return allowed if quota == "max" else max(1, min(allowed, int(quota) // int(period)))


def copy(source, folder):
    for part in "src", "tests":
        shutil.copytree(os.path.join(source, part), os.path.join(folder, part))
    for part in "Cargo.toml", "Cargo.lock":
        shutil.copy(os.path.join(source, part), folder)


def build(folder, sources):
    """The program with the tests. None if a check that is made while building fails."""
    # All files, also the unchanged ones: the last mistake may have been in another one.
    for name, text in sources.items():
        with open(os.path.join(folder, "src", name + ".rs"), "w") as f:
            f.write(text)
    command = ["cargo", "test", "--no-run", "--test", "hostile", "--message-format=json-render-diagnostics"]
    environment = os.environ | {"CARGO_TARGET_DIR": os.path.join(folder, "target")}
    done = subprocess.run(command, cwd=folder, env=environment, capture_output=True, text=True)
    errors = re.findall(r"^error.*", done.stderr, re.M)
    if errors and all("E0080" in error or "could not compile" in error for error in errors):
        return None
    if done.returncode != 0:
        raise RuntimeError("does not build: " + done.stderr[:1000])
    said = [json.loads(line) for line in done.stdout.splitlines()]
    return next(line["executable"] for line in said if line.get("executable"))


def test(folder, sources):
    """The groups of tests that failed, each with the number of failed tests or "never ends"."""
    program = build(folder, sources)
    if program is None:
        return {"building": "stops"}
    listed = subprocess.run([program, "--list"], capture_output=True, text=True, check=True).stdout
    groups = dict.fromkeys(re.findall(r"^(\w+)::.*: test$", listed, re.M))
    limited = ["sh", "-c", f'ulimit -c 0; ulimit -St {LIMIT}; exec "$0" "$@"', program, "--test-threads=1"]
    failed = {}
    for group in groups:
        run = subprocess.run(limited + [group + "::"], cwd=folder, text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        names = re.findall(r"^    (\w+::\w+)$", run.stdout, re.M)
        if run.returncode == -signal.SIGXCPU:
            failed[group] = "never ends"
        elif run.returncode != 0 and names:
            failed[group] = str(len(set(names)))
        elif run.returncode != 0:
            raise RuntimeError(f"{group} stopped with {run.returncode}: {run.stdout[-1000:]}")
    return failed


def main():
    wanted = sys.argv[1] if len(sys.argv) > 1 else ""
    chosen = [(n, m) for n, m in enumerate(MISTAKES, 1) if wanted in m[0] + ": " + m[1]]
    if not chosen:
        sys.exit("no mistake with this text")
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    count = collections.Counter()
    by_group = collections.Counter()
    alone = collections.Counter()
    os.makedirs(os.path.join(root, "build"), exist_ok=True)
    # The repository may change while this runs, so all copies are made from a first one.
    with (tempfile.TemporaryDirectory(prefix="mistakes-", dir=os.path.join(root, "build")) as below,
          concurrent.futures.ThreadPoolExecutor(workers()) as pool):
        first = os.path.join(below, "first")
        os.mkdir(first)
        copy(root, first)
        sources = {}
        for name in FILES:
            with open(os.path.join(first, "src", name + ".rs")) as f:
                sources[name] = f.read()
        for number, (file, name, right, *_) in enumerate(MISTAKES, 1):
            found = sources[file].count(right)
            if found != 1:
                sys.exit(f"{number} {file}: {name}: the text is there {found} times")
        failed = test(first, sources)
        if failed:
            sys.exit(f"without a mistake: {failed}")

        free = queue.SimpleQueue()
        for number in range(workers()):
            folder = os.path.join(below, str(number))
            os.mkdir(folder)
            copy(first, folder)
            free.put(folder)

        def put_in(mistake):
            file, name, right, wrong, *_ = mistake
            folder = free.get()
            try:
                return test(folder, sources | {file: sources[file].replace(right, wrong)})
            except RuntimeError as error:
                raise RuntimeError(f"{file}: {name}: {error}") from None
            finally:
                free.put(folder)

        results = pool.map(put_in, [mistake for _, mistake in chosen])
        for (number, (file, name, _, _, *reason)), failed in zip(chosen, results):
            says = ", ".join(f"{group} {what}" for group, what in failed.items())
            by_group.update(failed.keys())
            if len(failed) == 1:
                alone.update(failed.keys())
            if reason:
                count["NOTICED ALTHOUGH WITHOUT EFFECT" if failed else "without effect"] += 1
                says = f"NOTICED by {says}, but should be " * bool(failed) + "without effect: " + reason[0]
            else:
                count["noticed" if failed else "NOT NOTICED"] += 1
            print(f"{number:3} {file}: {name}: {says or 'NOT NOTICED'}", flush=True)
    print(f"{len(chosen)} put in: " + ", ".join(f"{n} {what}" for what, n in count.items()))
    print("noticed by: " + ", ".join(f"{group} {n}" for group, n in by_group.items()))
    print("noticed by no other group: " + (", ".join(f"{group} {n}" for group, n in alone.items()) or "none"))
    sys.exit(count["noticed"] + count["without effect"] != len(chosen))


main()
