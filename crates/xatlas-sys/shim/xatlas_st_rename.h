// Concordia's forced include for the single-threaded copy of xatlas.cpp (XA_MULTITHREADED=0):
// renames its namespace and C API so both copies link into one archive.
#ifndef CONCORDIA_XATLAS_ST_RENAME_H
#define CONCORDIA_XATLAS_ST_RENAME_H
#define xatlas xatlas_st
#define xatlasCreate xatlasStCreate
#define xatlasDestroy xatlasStDestroy
#define xatlasAddMesh xatlasStAddMesh
#define xatlasAddMeshJoin xatlasStAddMeshJoin
#define xatlasAddUvMesh xatlasStAddUvMesh
#define xatlasComputeCharts xatlasStComputeCharts
#define xatlasPackCharts xatlasStPackCharts
#define xatlasGenerate xatlasStGenerate
#define xatlasSetProgressCallback xatlasStSetProgressCallback
#define xatlasSetAlloc xatlasStSetAlloc
#define xatlasSetPrint xatlasStSetPrint
#define xatlasAddMeshErrorString xatlasStAddMeshErrorString
#define xatlasProgressCategoryString xatlasStProgressCategoryString
#define xatlasMeshDeclInit xatlasStMeshDeclInit
#define xatlasUvMeshDeclInit xatlasStUvMeshDeclInit
#define xatlasChartOptionsInit xatlasStChartOptionsInit
#define xatlasPackOptionsInit xatlasStPackOptionsInit
#endif
