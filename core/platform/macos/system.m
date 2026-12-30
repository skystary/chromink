#import <mach/mach.h>

// Use the SDK's Mach types and sizes, including on macOS 11.
size_t ink_available_memory(void) {
    mach_port_t host = mach_host_self();
    vm_statistics64_data_t stats = {0};
    mach_msg_type_number_t count = HOST_VM_INFO64_COUNT;
    kern_return_t result = host_statistics64(host, HOST_VM_INFO64, (host_info64_t)&stats, &count);
    mach_port_deallocate(mach_task_self(), host);
    if (result != KERN_SUCCESS) return 0;
    // free_count already includes speculative pages.
    size_t pages = (size_t)stats.free_count + stats.inactive_count + stats.purgeable_count;
    return pages * vm_kernel_page_size;
}
