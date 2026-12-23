use crate::ir_linear::{Instr, JumpTarget, Operator, Register};
use crate::ir_tree::{Body, Computation, DataSize, FunctionContext, SizedComp};

const ARP: Register = 0;

struct Generator {
    next_virtual_register: Register
}

impl Generator {
    fn new() -> Self {
        Generator {
            next_virtual_register: 0,
        }
    }

    fn new_register(&mut self) -> Register {
        self.next_virtual_register += 1;
        self.next_virtual_register
    }

    fn generate_function(&mut self, name: String, context: FunctionContext, body: Body) -> Vec<Instr> {
        let reg = self.new_register();
        let mut code = vec![
            Instr::Pop(reg),
            Instr::StoreDynamic(reg, ARP, 0),
        ];

        code.append(&mut self.generate_body(body));

        code.push(Instr::Jump(JumpTarget::InstructionDynamic(ARP)));
        code
    }

    fn generate_body(&mut self, body: Body) -> Vec<Instr> {
        todo!()
    }

    fn generate_call(&mut self, function: &String, arguments: &Vec<SizedComp>, fun_context: &FunctionContext) -> Vec<Instr> {
        let r_new_frame_start = self.new_register();

        let mut code = vec![
            Instr::OperationImmediate(Operator::Add, ARP, fun_context.args_size + 1, r_new_frame_start)
        ];

        let offset = 0;

        for argument in arguments {
            // code.append(&mut generate_calculation(argument, ...));
            for i in 0..argument.1 {
                let r_temp = self.new_register();
                code.append(&mut vec![
                    Instr::Pop(r_temp),
                    Instr::StoreDynamic(r_temp, r_new_frame_start, offset + i),
                ]);
            }
        }

        let label = format!("func@{}", function);
        code.append(&mut vec![
            Instr::Copy(r_new_frame_start, ARP),
            Instr::OperationImmediate(Operator::Add, ARP, offset, ARP),
            Instr::Call(JumpTarget::Label(label)),
        ]);
        code
    }

    fn generate_computation(&mut self, (comp, size): &SizedComp, fun_context: &FunctionContext) -> Vec<Instr> {
        let mut code = Vec::new();
        match &**comp {
            Computation::Constant(val) => {
                let r_temp = self.new_register();
                code.push(Instr::LoadImmediate(val.clone(), r_temp));
                code.push(Instr::Push(r_temp));
            }
            Computation::LocalVar(offset) => {
                return self.load_memory(size, ARP, *offset)
            }
            Computation::LocalArg(offset) => {
                return self.load_memory(size, ARP, *offset - fun_context.args_size)
            }
            Computation::Call(name, args) => {
                code.append(&mut self.generate_call(name, args, fun_context))
            }
            Computation::Dereference(inner) => {
                let r_address = self.new_register();
                code.append(&mut self.generate_computation(inner, fun_context));
                code.push(Instr::Pop(r_address));
                code.append(&mut self.load_memory(size, r_address, 0));
            }
            Computation::AddressOfVar(offset) => {
                let r_address = self.new_register();
                code.push(Instr::OperationImmediate(Operator::Add, ARP, offset + 1, r_address));
                code.push(Instr::Push(r_address));
            }
            Computation::AddressOfArg(offset) => {
                let r_address = self.new_register();
                code.push(Instr::OperationImmediate(Operator::Sub, ARP, fun_context.args_size - r_address, r_address));
                code.push(Instr::Push(r_address));
            }
            Computation::Access(_, ..) => {}
            Computation::Zero => {}
            Computation::Array(_) => {}
            Computation::Calculation(_, _, _) => {}
        }
        code
    }

    fn load_memory(&mut self, size: &DataSize, address: Register, offset: DataSize) -> Vec<Instr> {
        let mut code = Vec::new();
        for i in 0..*size {
            let r_temp = self.new_register();
            code.push(Instr::LoadDynamic(address, i + offset, r_temp));
            code.push(Instr::Push(r_temp));
        }
        code
    }
}



/*
stack frame

local variables
return address <- activation record pointer
arguments
*/