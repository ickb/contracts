//! Where the other proofs say panic or out of memory: each of these entries ends the script with exit code -1.
use crate::engine::*;

const EXIT: u64 = 93;
const EXITED: u64 = 0xffff_0020;

pub fn prove(files: &Files) -> Vec<Statement> {
    SCRIPTS
        .map(|script| {
            let code = Code::new(files, script);
            let mut ex = Exec::<()>::new(&code.elf).stop_at([EXITED]).answer_syscalls(|_, mut s| {
                holds(&all(&[s.regs[A7].eq(EXIT), s.regs[A0].eq(-1)]), &s.path, "exit(-1)");
                s.pc = EXITED;
                vec![s]
            });
            for at in [code.at.panic, code.at.panic_fmt, code.at.bounds_check, code.at.out_of_memory] {
                if at != 0 {
                    let mut s = enter(at, []);
                    if at == code.at.panic_fmt {
                        s.regs[A1] = Block::new("location").at(0).into();
                    }
                    let ends = ex.run(s);
                    assert!(!ends.is_empty() && ends.iter().all(|s| s.pc == EXITED), "exits");
                }
            }
            let text = format!("{script}: every panic and running out of memory reach the exit syscall with code -1");
            Statement::new(format!("panic_{script}"), text).with(script, [&ex])
        })
        .into()
}
