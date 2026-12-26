// Typed JavaScript view of the wasm32 C ABI. Pointer/i32 values are JS numbers;
// i64 arguments/results are bigints. Optional exports have existing runtime
// capability checks; a type does not grant ownership or authorize a binding.
export type StopCode = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 15;
interface ResidentBindings {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;

  // Launch input and root image.
  sods_admission_work(index: number): bigint;
  sods_cmc_contract?(): number;
  sods_compiler(): number;
  sods_entry_bind(first: number): number;
  sods_entry_packet?(which: number): number;
  sods_input(length: number): number;
  sods_input_pointer(): number;
  sods_output_length(): number;
  sods_output_pointer(): number;
  sods_prepare_direct_v1?(bias: bigint, explicit: number): number;
  sods_prepare_input(bias: bigint, explicit: number): number;
  sods_program_contract?(): number;
  sods_program_load(bias: bigint, explicit: number): number;
  sods_source_begin(length: bigint, bias: bigint, explicit: number): number;
  sods_source_commit(): number;
  sods_source_length(): number;
  sods_source_offset(): bigint;
  sods_source_pointer(): number;
  sods_source_work(index: number): bigint;
  sods_stage_entry(): number;
  sods_translate(bias: bigint, explicit: number): number;
  sods_wrap_entry(bias: bigint, explicit: number): number;

  // Process owner and dispatch.
  sods_clock(slot: number): void;
  sods_discard(): void;
  sods_entry_enable?(): number;
  sods_next_grant?(): number;
  sods_entry_work?(i: number): number;
  sods_exit(): number;
  sods_fault_address(): bigint;
  sods_cut_refusal?(): number;
  sods_flags(): bigint;
  sods_grant(): bigint;
  sods_load(): number;
  sods_linux?(kernel: number, initrd: number, ram: number): number;
  sods_linux_boot?(kernel: number, initrd: number, ram: number, size: number, kind: number, seed: number): number;
  sods_batch_ready?(): number;
  sods_abandon_batch?(): void;
  sods_batch_copies?(): void;
  sods_batch_settle?(): void;
  sods_batch?(argBytes: number): number;
  sods_batch_prepare?(argBytes: number): number;
  sods_batch_output?(): number;
  sods_mode?(): number;
  sods_transmit?(line: number): number;
  sods_receive?(byte: number, line: number): number;
  sods_device_attach?(): number;
  sods_device_next?(): number;
  sods_device_reply?(device: number, queue: number, token: number): number;
  sods_device_config?(device: number, at: number): number;
  sods_device_restart?(): void;
  sods_live?(epoch: bigint): bigint;
  sods_idle?(): bigint;
  sods_elapse?(units: bigint): void;
  sods_instruction_byte?(offset: number): number;
  sods_physical?(address: bigint): number;
  sods_owner(): bigint;
  sods_pc(): bigint;
  sods_register(index: number): bigint;
  sods_run(budget: number): StopCode;
  sods_run_cooperative(budget: number): StopCode;
  sods_run_snapshot?(budget: number, cooperative: number, slot: number): StopCode;
  sods_start(): number;
  sods_work(index: number): bigint;

  // Reusable native preparation and private directory.
  sods_bind(request: bigint, slot: number): number;
  sods_bind_cursor?(request: bigint, slot: number): number;
  sods_catalog_commit(owner: bigint, token: bigint, total: number): number;
  sods_catalog_entry(): bigint;
  sods_catalog_export(): number;
  sods_catalog_invalidate(bucket: number, slot: number): void;
  sods_catalog_pause_empty?(image: bigint, reader: bigint): number;
  sods_catalog_request(field: number): bigint;
  sods_catalog_resume_consuming?(image: bigint, reader: bigint): number;
  sods_catalog_scope(image: bigint, reader: bigint): number;
  sods_compile_entries(): number;
  sods_enable_templates?(contract: number): number;
  sods_entry_artifact(pc: bigint): bigint;
  sods_entry_generation(pc: bigint): bigint;
  sods_learning_enable(consume: number): number;
  sods_learning_export(plan: number): number;
  sods_linked_entries?(): number;
  sods_linked_meter(): number;
  sods_loop_artifact(): number;
  sods_loop_length(): number;
  sods_loop_pointer(): number;
  sods_loop_request(): bigint;
  sods_private_recipe_retention?(): number;
  sods_region_read(memory: number, address: bigint, length: number, out: number): number;
  sods_region_scoped_read?(memory: number, address: bigint, length: number, out: number): number;
  sods_region_target?(frame: number, slot: number): number;
  sods_region_effect?(frame: number, index: number, a: bigint, b: bigint, flags: bigint): number;
  sods_region_stack(frame: number, first: bigint, second: bigint): number;
  sods_released_slot(): number;
  sods_retain_preparation?(request: bigint, artifact: number): number;
  sods_template_contract?(): number;

  // External calls, owner memory and acknowledged output.
  sods_ack_abort(owner: bigint, local: bigint): number;
  sods_ack_accept(owner: bigint, local: bigint): number;
  sods_ack_enable(owner: bigint, realm_lo: bigint, realm_hi: bigint): number;
  sods_ack_issue(owner: bigint, local: bigint): number;
  sods_ack_publish(owner: bigint, local: bigint): number;
  sods_ack_wire(owner: bigint, local: bigint): bigint;
  sods_ack_word(owner: bigint, word: number): bigint;
  sods_call_check(owner: bigint, ticket: bigint): number;
  sods_call_copy_in(owner: bigint, ticket: bigint, address: bigint, length: number): number;
  sods_call_copy_out(owner: bigint, ticket: bigint, address: bigint): number;
  sods_call_exit(owner: bigint, ticket: bigint, status: number): number;
  sods_call_field(index: number): bigint;
  sods_call_prefix(owner: bigint, ticket: bigint, address: bigint, length: number, access: number): bigint;
  sods_call_resume(owner: bigint, ticket: bigint, value: bigint, has_fs: number, fs: bigint): number;
  sods_call_ticket(): bigint;
  sods_context_word(index: number): bigint;
  sods_external_calls(): number;
  sods_mapped_enter(owner: bigint): number;
  sods_mapped_new(entry: bigint, stack: bigint, fetch: number, copy: number, probe: number, epoch: number, valid: number): number;
  sods_program_check(owner: bigint, ticket: bigint, pc: bigint, phase: number, left: number): number;
  sods_program_connect(address: number, service: number): number;

  // Linked program roots additionally publish their exact immutable origin.
  sods_root_read?(offset: number): number;
  sods_root_release?(): void;
  sods_root_size?: WebAssembly.Global<'i32'>;
  sods_root_bias?: WebAssembly.Global<'i64'>;
  sods_root_explicit?: WebAssembly.Global<'i32'>;
}
export type EngineExports = WebAssembly.Exports & ResidentBindings;

export type ProgramExports = EngineExports & {
  resume(): number;
  address(address: bigint, length: bigint, access: number): number;
  sods_root_release(): void;
};

interface DirectoryBindings {
  memory: WebAssembly.Memory;
  observe(pc: number, rule: number, chunk: number): number;
  associate(pc: number, stamp: bigint, plan: number): number;
  stamp(pc: number): bigint;
  version(): bigint;
  section_version(key: number): bigint;
  newest_section(): number;
  older_section(key: number): number;
  stat(which: number): number;
  envelope(key: number, known: number, base: bigint): number;
  reply_pointer(): number;
  module_input?(length: number): number;
  module_same(id: number): number;
  module_reserve(keep: number): number;
  module_release(id: number): void;
}
export type DirectoryExports = WebAssembly.Exports & DirectoryBindings;
