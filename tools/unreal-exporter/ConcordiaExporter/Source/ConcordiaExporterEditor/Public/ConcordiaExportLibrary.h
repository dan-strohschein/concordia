// Concordia Exporter: what Python can't reach, as JSON strings the Python export writes into the
// bundle. Our own code, MIT OR Apache-2.0; written against Unreal's public API reference only.

#pragma once

#include "CoreMinimal.h"
#include "Kismet/BlueprintFunctionLibrary.h"
#include "ConcordiaExportLibrary.generated.h"

class ALandscapeProxy;
class UBlueprint;
class UMaterialInterface;
class UStaticMesh;

/** Dumps for the Python exporter (`unreal.ConcordiaExportLibrary` in Python). */
UCLASS()
class CONCORDIAEXPORTEREDITOR_API UConcordiaExportLibrary : public UBlueprintFunctionLibrary
{
	GENERATED_BODY()

public:
	/** Components, variables, graphs and timelines of a Blueprint, as JSON. */
	UFUNCTION(BlueprintCallable, Category = "Concordia|Export")
	static FString DumpBlueprint(UBlueprint* Blueprint);

	/** A material's expressions, their links and the root inputs, as JSON. */
	UFUNCTION(BlueprintCallable, Category = "Concordia|Export")
	static FString DumpMaterialGraph(UMaterialInterface* Material);

	/** A static mesh's simple collision and collision complexity, as JSON (cm). */
	UFUNCTION(BlueprintCallable, Category = "Concordia|Export")
	static FString DumpBodySetup(UStaticMesh* Mesh);

	/** Writes a landscape's height map (r16) and weight maps (r8) into Directory; their description as JSON. */
	UFUNCTION(BlueprintCallable, Category = "Concordia|Export")
	static FString ExportLandscape(ALandscapeProxy* Landscape, const FString& Directory);
};
