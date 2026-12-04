// Concordia Exporter: the editor module (Blueprint, material graph, body setup and landscape
// dumps, and the commandlet). Our own code, MIT OR Apache-2.0; written against Unreal's public
// API reference only.

using UnrealBuildTool;

public class ConcordiaExporterEditor : ModuleRules
{
	public ConcordiaExporterEditor(ReadOnlyTargetRules Target) : base(Target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PublicDependencyModuleNames.AddRange(new string[] { "Core", "CoreUObject", "Engine" });

		PrivateDependencyModuleNames.AddRange(new string[]
		{
			"BlueprintGraph",
			"Json",
			"Kismet",
			"Landscape",
			"PhysicsCore",
			"PythonScriptPlugin",
			"UnrealEd",
		});
	}
}
