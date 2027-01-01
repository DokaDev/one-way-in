// SPDX-License-Identifier: GPL-2.0-or-later
//! Ranges against page tables in ordinary memory, compared byte by byte with a slow version.

use syscall_entry::numbers::Error;
use syscall_entry::{Access, UserRange, look_up};

use crate::rng::Rng;

const PRESENT: u64 = 1;
const WRITABLE: u64 = 2;
const USER: u64 = 4;
const LARGE: u64 = 128;
const OPEN: u64 = PRESENT | WRITABLE | USER;
/// What the CPU also has in an entry, or ignores: caching, accessed, dirty, global, free bits,
/// keys, no execution. The program can use the page in spite of all of them.
const OTHERS: u64 = 0xfff0_0000_0000_0f78;

/// Physical addresses. Nothing is there.
const NOWHERE: u64 = 0x000f_dead_beef_0000;

struct Memory {
    /// Physical address and entries. The first one is the highest.
    tables: Vec<(u64, [u64; 512])>,
    rng: Rng,
}

impl Memory {
    fn new() -> Self {
        let mut memory = Self {
            tables: Vec::new(),
            rng: Rng::new(1),
        };
        memory.add_table();
        memory
    }

    /// Any page of the 2^52 bytes that an entry can name.
    fn free_page(&mut self) -> u64 {
        self.rng.below(1 << 40) * 4096
    }

    fn add_table(&mut self) -> u64 {
        let address = self.free_page();
        assert!(self.tables.iter().all(|(other, _)| *other != address));
        self.tables.push((address, [0; 512]));
        address
    }

    fn cr3(&self) -> u64 {
        self.tables[0].0
    }

    fn table(&mut self, address: u64) -> &mut [u64; 512] {
        let mut all = self.tables.iter_mut();
        &mut all.find(|(start, _)| *start == address).unwrap().1
    }

    fn read(&self, address: u64) -> u64 {
        assert_eq!(address % 8, 0);
        let mut all = self.tables.iter();
        let table = all.find(|(start, _)| (*start..*start + 4096).contains(&address));
        let (start, entries) = table.unwrap_or_else(|| panic!("no table at {address:#x}"));
        entries[(address - start) as usize / 8]
    }

    /// Leads to this page, through tables that allow everything.
    fn map(&mut self, address: u64, entry: u64) {
        let mut table = self.cr3();
        for size in [1 << 39, 1 << 30, 1 << 21] {
            let index = (address / size % 512) as usize;
            if self.table(table)[index] == 0 {
                self.table(table)[index] = self.add_table() | OPEN;
            }
            table = self.table(table)[index] - OPEN;
        }
        self.table(table)[(address / 4096 % 512) as usize] = entry;
    }

    /// The rules once more, for a single byte: its physical address.
    fn slow_byte(&self, address: u64, access: Access) -> Result<u64, Error> {
        let mut entries = Vec::new();
        let mut table = self.cr3();
        for size in [1 << 39, 1 << 30, 1 << 21, 1 << 12] {
            let entry = self.read(table + address / size % 512 * 8);
            let has = |bit| entry / bit % 2 == 1;
            if !has(PRESENT) || !has(USER) || (size > 4096 && has(LARGE)) {
                return Err(Error::Missing);
            }
            entries.push(entry);
            table = entry % (1 << 52) / 4096 * 4096;
        }
        let writable = entries.iter().all(|entry| entry / WRITABLE % 2 == 1);
        if access == Access::Write && !writable {
            return Err(Error::ReadOnly);
        }
        Ok(table + address % 4096)
    }

    /// Returns what came out, the same from both.
    fn compare(&self, start: u64, length: u64, access: Access) -> Result<(), Error> {
        let bytes = start..start + length;
        let slow: Result<Vec<u64>, Error> = bytes.map(|a| self.slow_byte(a, access)).collect();

        let mut reads = 0;
        let range = UserRange::new(start, length).unwrap();
        let pieces = look_up(range, access, self.cr3() | 0xfff, |address| {
            reads += 1;
            self.read(address)
        });
        let pages = (start + length - 1) / 4096 - start / 4096 + 1;
        assert!(reads <= 4 * pages);
        let fast = pieces.map(|pieces| {
            assert_eq!(reads, 4 * pages);
            assert_eq!(pieces.iter().count() as u64, pages);
            let bytes = pieces
                .iter()
                .flat_map(|p| p.physical..p.physical + p.length);
            bytes.collect::<Vec<u64>>()
        });
        assert!(
            fast == slow,
            "{start:#x}, {length:#x}, {access:?}: {:?} instead of {:?}",
            fast.map(|bytes| bytes.len()),
            slow.map(|bytes| bytes.len())
        );
        slow.map(|_| ())
    }
}

/// One page, each of the 4 entries with every combination of the 4 bits that matter, all other bits
/// 0 or 1.
#[test]
fn every_combination_of_bits() {
    let address = 0x1234_5678_9000;
    let mut memory = Memory::new();
    let path: Vec<(u64, usize)> = {
        memory.map(address, NOWHERE | OPEN);
        let mut table = memory.cr3();
        let sizes = [1 << 39, 1 << 30, 1 << 21, 1 << 12];
        let path = sizes.map(|size: u64| {
            let index = (address / size % 512) as usize;
            let here = (table, index);
            table = memory.table(table)[index] - OPEN;
            here
        });
        path.to_vec()
    };
    let mut count = [0_u64; 3];
    for bits in 0..1_u64 << 16 {
        for others in [0, OTHERS] {
            for level in 0..4 {
                let chosen = bits >> (4 * level);
                let mut entry = others;
                for (n, bit) in [PRESENT, WRITABLE, USER, LARGE].into_iter().enumerate() {
                    entry |= if chosen >> n & 1 == 1 { bit } else { 0 };
                }
                // Only an entry that leads to a table has its address.
                let leads_on = entry & (PRESENT | USER | LARGE) == PRESENT | USER;
                entry |= match path.get(level + 1) {
                    Some((next, _)) if leads_on => *next,
                    _ => NOWHERE,
                };
                let (table, index) = path[level];
                memory.table(table)[index] = entry;
            }
            for access in [Access::Read, Access::Write] {
                count[match memory.compare(address + 8, 8, access) {
                    Ok(()) => 0,
                    Err(Error::Missing) => 1,
                    Err(_) => 2,
                }] += 1;
            }
        }
    }
    // Present and user at all levels, large only at the lowest: 2 ways for each of the 4 writable
    // bits and for the last large bit.
    let open = 2 * 2 * 16;
    assert_eq!(count[0], open + open / 16);
    assert_eq!(count[2], open - open / 16);
    println!("open, missing, read-only: {count:?}");
}

/// Three pages, each open, read-only, only for the kernel or missing, across the borders of the
/// tables of every level.
#[test]
fn every_combination_of_neighbours() {
    let mut count = 0;
    for first in [
        0,
        // The next page is in another table of the lowest, second and third level.
        (1 << 21) - 4096,
        (1 << 30) - 4096,
        (1 << 39) - 4096,
        // The last three pages of a program.
        (1 << 47) - 4 * 4096,
    ] {
        let mut memory = Memory::new();
        for states in 0..64 {
            for page in 0..3 {
                let bits = [OPEN, PRESENT | USER, PRESENT | WRITABLE, WRITABLE | USER];
                let entry = memory.free_page() | bits[states >> (2 * page) & 3];
                memory.map(first + page as u64 * 4096, entry);
            }
            for (offset, length) in [
                (0, 1),
                (0, 4096),
                (0, 4097),
                (0, 3 * 4096),
                (1, 4096),
                (4088, 8),
                (4089, 8),
                (4095, 1),
                (4095, 2),
                (4095, 4097),
                (4095, 4098),
                (4096, 4096),
                (8191, 4097),
                (8192, 4096),
            ] {
                for access in [Access::Read, Access::Write] {
                    count += u64::from(memory.compare(first + offset, length, access).is_ok());
                }
            }
        }
    }
    println!("{count} ranges were open");
    assert!(count > 1000);
}

/// 17 pages, and each of them once the one that does not fit, with another one behind it.
#[test]
fn largest_range() {
    let start = 0x40_0000_0000 - 5 * 4096 - 1;
    let mut memory = Memory::new();
    let open = |memory: &mut Memory, page: u64| {
        let entry = memory.free_page() | OPEN;
        memory.map(start / 4096 * 4096 + page * 4096, entry);
    };
    (0..17).for_each(|page| open(&mut memory, page));
    assert_eq!(memory.compare(start, 65536, Access::Write), Ok(()));
    assert_eq!(memory.compare(start + 1, 65536, Access::Write), Ok(()));
    for page in 0..17 {
        let address = start / 4096 * 4096 + page * 4096;
        let read_only = memory.free_page() | PRESENT | USER;
        memory.map(address, read_only);
        if page < 16 {
            memory.map(address + 4096, 0);
        }
        let found = memory.compare(start, 65536, Access::Write);
        assert_eq!(found, Err(Error::ReadOnly));
        let found = memory.compare(start, 65536, Access::Read);
        assert_eq!(
            found,
            if page < 16 {
                Err(Error::Missing)
            } else {
                Ok(())
            }
        );
        open(&mut memory, page);
        if page < 16 {
            open(&mut memory, page + 1);
        }
    }
}
