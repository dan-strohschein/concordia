// Concordia's shim: the thread count xatlas sees, and the C compiler's struct sizes.
#include <atomic>
#include <thread>
#include "xatlas_c.h"

static std::atomic<unsigned int> s_threads{1};

// xatlas reads std::thread::hardware_concurrency (renamed by xatlas_libm.h); the wrapper sets it.
unsigned int std::thread::cm_xa_hardware_concurrency() noexcept
{
	return s_threads.load();
}

extern "C" void cm_xa_set_threads(unsigned int threads)
{
	s_threads.store(threads);
}

extern "C" size_t cm_xa_struct_size(unsigned int which)
{
	switch (which) {
	case 0: return sizeof(xatlasChart);
	case 1: return sizeof(xatlasVertex);
	case 2: return sizeof(xatlasMesh);
	case 3: return sizeof(xatlasAtlas);
	case 4: return sizeof(xatlasMeshDecl);
	case 5: return sizeof(xatlasChartOptions);
	case 6: return sizeof(xatlasPackOptions);
	default: return 0;
	}
}
