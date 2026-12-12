// macOS SDK. Sample only the benchmarked Agent PID.
#include <libproc.h>
#include <sys/resource.h>
#include <mach/mach_time.h>
#include <stdint.h>
int read_sample(int pid, double *values) {
    struct rusage_info_v6 r = {0};
    mach_timebase_info_data_t timebase;
    if (mach_timebase_info(&timebase) != KERN_SUCCESS ||
        proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&r)) return -1;
    values[0] = (r.ri_user_time + r.ri_system_time) * ((double)timebase.numer / timebase.denom) / 1e9;
    values[1] = r.ri_resident_size / 1048576.;
    values[2] = r.ri_phys_footprint / 1048576.;
    values[3] = r.ri_pkg_idle_wkups;
    values[4] = r.ri_interrupt_wkups;
    values[5] = r.ri_energy_nj / 1e6; // mJ
    values[6] = r.ri_instructions / 1e6;
    return 0;
}
