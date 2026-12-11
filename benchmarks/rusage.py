# python3 rusage.py <pid>...: prints the CPU ns, instructions and cycles of the processes, summed (macOS, proc_pid_rusage v4).
import ctypes, sys
lib = ctypes.CDLL('/usr/lib/libproc.dylib')
names = '''user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size phys_footprint proc_start_abstime
proc_exit_abstime child_user_time child_system_time child_pkg_idle_wkups child_interrupt_wkups child_pageins child_elapsed_abstime
diskio_bytesread diskio_byteswritten qos_default qos_maintenance qos_background qos_utility qos_legacy qos_user_initiated
qos_user_interactive billed_system_time serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles
billed_energy serviced_energy interval_max_phys_footprint runnable_time'''.split()
class Info(ctypes.Structure):
  _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [(n, ctypes.c_uint64) for n in names]
class Timebase(ctypes.Structure):
  _fields_ = [('numer', ctypes.c_uint32), ('denom', ctypes.c_uint32)]
tb = Timebase(); ctypes.CDLL('/usr/lib/libSystem.dylib').mach_timebase_info(ctypes.byref(tb))
cpu = ins = cyc = 0
for pid in sys.argv[1:]:
  info = Info()
  if lib.proc_pid_rusage(int(pid), 4, ctypes.byref(info)) == 0:
    cpu += (info.user_time + info.system_time) * tb.numer // tb.denom
    ins += info.instructions; cyc += info.cycles
print(cpu, ins, cyc)
